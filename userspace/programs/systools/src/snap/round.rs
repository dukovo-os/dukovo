// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A round of the `snap` service (ADR 0461, ADR 1233): the snapshots that
//! are due, then each place pruned, then room made on a disk that is nearly
//! full, then the snapshots that could not be made before, once more.
//!
//! A place gets one snapshot a day whatever else is so. The others, one
//! for each hour in which something in the place changed, are a comfort,
//! which the machine makes only with power and room to spare, and which are
//! the first to go when the room is short.

use std::io::{self, Write};
use std::path::Path;

use file_versions::Rule;
use supplies::{Charge, State};

use super::keep::hour_of;
use super::{
    Place, Settings, Snapshot, create, local_day, place, prune, remove, retention, snapshots,
};
use crate::df;
use crate::subvolume;
use crate::util::{self, Fail};

/// The charge, in percent, that a battery that runs down has at least for
/// a snapshot of the hour.
const LEAST_CHARGE: u8 = 20;

/// One part in this many of a disk is free at least, 5 percent, for the
/// snapshots of the hours.
const LEAST_FREE: u64 = 20;

/// What the rounds before told of each place that failed, so that the same
/// words are not said again each hour.
#[derive(Default)]
pub(super) struct Told(Vec<(String, String)>);

impl Told {
    /// Says how `path` failed, unless it was said the round before. Returns
    /// whether it did not fail.
    fn hear(&mut self, path: &str, result: Result<(), Fail>) -> bool {
        let before = self.0.iter().position(|(at, _)| at == path).map(|i| self.0.remove(i).1);
        let Err(fail) = result else { return true };
        if before.as_ref() != Some(&fail.message) {
            say(&format!("{}; skipped", fail.message));
        }
        self.0.push((path.to_string(), fail.message));
        false
    }
}

/// Writes a line of the service's log.
fn say(line: &str) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "snap: {line}").and_then(|()| out.flush());
}

/// What a round does to the places, which the tests stand in for.
trait Disks {
    /// A place to keep snapshots of.
    type Place;

    /// The place at `path`, with whether a snapshot of it is due; none for
    /// one not on Btrfs.
    fn look(&mut self, path: &str) -> Result<Option<(Self::Place, bool)>, Fail>;

    /// Makes a snapshot of `place`.
    fn make(&mut self, place: &Self::Place) -> Result<(), Fail>;

    /// Removes the snapshots of `place` that are not kept.
    fn prune(&mut self, place: &Self::Place) -> Result<(), Fail>;

    /// Removes hourly snapshots of `places` from disks that are nearly full.
    fn make_room(&mut self, places: &[Self::Place]) -> Result<(), Fail>;
}

/// The places on Btrfs, as they are at `now`, kept by `rule`.
struct Btrfs {
    rule: Rule,
    now: u64,
}

impl Disks for Btrfs {
    type Place = Place;

    fn look(&mut self, path: &str) -> Result<Option<(Place, bool)>, Fail> {
        if subvolume::info(Path::new(path)).is_ok_and(|info| info.is_none()) {
            return Ok(None);
        }
        let place = place(Path::new(path))?;
        let snaps = snapshots(&place)?;
        let changed = subvolume::info(&place.top)?.map_or(0, |info| info.changed_transaction);
        let spare = || Ok(has_power(charge().as_ref()) && !is_nearly_full(&place)?);
        let due = is_due(&snaps, self.now, changed, self.rule.hourly > 0, spare)?;
        Ok(Some((place, due)))
    }

    fn make(&mut self, place: &Place) -> Result<(), Fail> {
        let name = create(place, None)?;
        say(&format!("{}: made {}", place.top.display(), place.shown.join(name).display()));
        Ok(())
    }

    fn prune(&mut self, place: &Place) -> Result<(), Fail> {
        for name in prune(place, self.rule)? {
            say(&format!("{}: removed {name}", place.top.display()));
        }
        Ok(())
    }

    fn make_room(&mut self, places: &[Place]) -> Result<(), Fail> {
        make_room(places, self.rule)
    }
}

/// One round. A place that is not there, or fails, is skipped and told of;
/// a place not on Btrfs, as on the live system, is passed over. Returns
/// whether every place was done.
pub(super) fn round(settings: &Settings, told: &mut Told) -> bool {
    let mut btrfs = Btrfs { rule: settings.rule, now: util::now_ns() };
    round_on(&mut btrfs, &settings.places, told)
}

/// The round of the places at `paths`: for each its snapshot if one is due,
/// then its pruning, and at the end room made on the disks. A snapshot that
/// could not be made, as on a full disk, holds back neither: it is tried once
/// more after them.
fn round_on<D: Disks>(disks: &mut D, paths: &[String], told: &mut Told) -> bool {
    let (mut places, mut rounds, mut done) = (Vec::new(), Vec::new(), true);
    for path in paths {
        match disks.look(path) {
            Ok(Some((place, due))) => {
                let made = !due || disks.make(&place).is_ok();
                let pruned = disks.prune(&place);
                rounds.push((path, places.len(), made, pruned));
                places.push(place);
            }
            Ok(None) => done &= told.hear(path, Ok(())),
            Err(fail) => done &= told.hear(path, Err(fail)),
        }
    }
    let room = disks.make_room(&places);
    for (path, at, made, pruned) in rounds {
        let again = if made { Ok(()) } else { disks.make(&places[at]) };
        done &= told.hear(path, again.and(pruned));
    }
    told.hear("", room) && done
}

/// Whether a place with the snapshots `snaps` gets one at `now`: the first
/// of the day always, and with `hourly` the first of the hour, if the place
/// changed since the newest and the machine has the means to `spare`.
///
/// `changed` is the transaction that last changed the place. A snapshot is
/// made in a transaction of its own, after one that holds all it has, so a
/// change of that number or a later one came after it.
fn is_due(
    snaps: &[Snapshot],
    now: u64,
    changed: u64,
    hourly: bool,
    spare: impl FnOnce() -> Result<bool, Fail>,
) -> Result<bool, Fail> {
    let timed = || snaps.iter().filter(|snap| snap.timed()).map(|snap| &snap.info);
    if !timed().any(|info| local_day(info.made) == local_day(now)) {
        return Ok(true);
    }
    let newest = timed().map(|info| info.made_transaction).max().unwrap_or(0);
    let has_this_hour = timed().any(|info| hour_of(info.made) == hour_of(now));
    if !hourly || has_this_hour || changed < newest {
        return Ok(false);
    }
    spare()
}

/// The machine's battery, if it has one.
fn charge() -> Option<Charge> {
    supplies::charge(Path::new(supplies::POWER_SUPPLY))
}

/// Whether there is the power for a snapshot of the hour.
fn has_power(charge: Option<&Charge>) -> bool {
    charge.is_none_or(|charge| {
        charge.on_mains || charge.state != State::Discharging || charge.percent >= LEAST_CHARGE
    })
}

/// Whether the disk that holds `place` is nearly full.
fn is_nearly_full(place: &Place) -> Result<bool, Fail> {
    let space = df::statvfs(place.top.as_os_str())
        .map_err(|err| util::failed(&place.top.display(), err))?;
    Ok(space.available < space.size / LEAST_FREE)
}

/// Removes the snapshots of `places` that are kept only for their hour,
/// the oldest first whichever place it is of, from each disk that is nearly
/// full until it is not. Removing one frees its room before it returns.
fn make_room(places: &[Place], rule: Rule) -> Result<(), Fail> {
    let mut hours = Vec::new();
    for place in places {
        if is_nearly_full(place)? {
            let snaps = snapshots(place)?;
            let only_hourly =
                retention(&snaps, rule).into_iter().filter(|(_, why)| why.only_hourly());
            hours.extend(
                only_hourly.map(|(i, _)| (snaps[i].info.made, place, snaps[i].name.clone())),
            );
        }
    }
    hours.sort_by_key(|(made, ..)| *made);
    for (_, place, name) in hours {
        if is_nearly_full(place)? && remove(place, &name)? {
            say(&format!("{}: removed {name}: the disk is nearly full", place.top.display()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subvolume::Info;

    const HOUR: u64 = 3_600_000_000_000;

    /// 2030-01-05 12:10 in UTC.
    const NOW: u64 = 1_893_845_400_000_000_000;

    /// A snapshot named by its time, made `before` nanoseconds before
    /// [`NOW`] in transaction `transaction`.
    fn snap(before: u64, transaction: u64) -> Snapshot {
        let info = Info { made: NOW - before, made_transaction: transaction, ..Info::default() };
        Snapshot { name: "2030-01-05-0000".into(), info }
    }

    fn due(snaps: &[Snapshot], changed: u64, hourly: bool, spare: bool) -> bool {
        is_due(snaps, NOW, changed, hourly, || Ok(spare)).ok().unwrap()
    }

    #[test]
    fn the_first_of_a_day_is_always_due() {
        assert!(due(&[], 0, false, false));
        assert!(due(&[snap(72 * HOUR, 10)], 5, false, false));
        // One given a name does not count: it may be deleted any time.
        let mut named = snap(HOUR / 60, 10);
        named.name = "before-the-move".into();
        assert!(due(&[named], 5, true, true));
    }

    #[test]
    fn an_hour_gets_one_when_the_place_changed_and_the_machine_can_spare_it() {
        let snaps = [snap(2 * HOUR, 10), snap(HOUR, 20)];
        assert!(due(&snaps, 25, true, true));
        // A write in the transaction that made the snapshot came after it.
        assert!(due(&snaps, 20, true, true));
        assert!(!due(&snaps, 19, true, true), "nothing changed");
        assert!(!due(&snaps, 25, true, false), "no power or no room");
        assert!(!due(&snaps, 25, false, true), "no hours are kept");
    }

    #[test]
    fn an_hour_that_has_one_gets_no_other() {
        assert!(!due(&[snap(9 * HOUR / 60, 10)], 25, true, true));
        // 12:10 and 11:59 are not of one hour.
        assert!(due(&[snap(11 * HOUR / 60, 10)], 25, true, true));
    }

    #[test]
    fn a_battery_below_twenty_percent_that_runs_down_makes_none() {
        let charge = |percent, state, on_mains| Charge {
            percent,
            state,
            on_mains,
            energy_uwh: None,
            full_uwh: None,
            power_uw: None,
        };
        assert!(has_power(None));
        assert!(has_power(Some(&charge(20, State::Discharging, false))));
        assert!(!has_power(Some(&charge(19, State::Discharging, false))));
        assert!(has_power(Some(&charge(3, State::Charging, true))));
        assert!(has_power(Some(&charge(3, State::Discharging, true))));
    }

    /// Disks that note what is done to them, on which no snapshot can be
    /// made until `frees` was asked for.
    #[derive(Default)]
    struct Full {
        frees: &'static str,
        done: Vec<String>,
    }

    impl Disks for Full {
        type Place = String;

        fn look(&mut self, path: &str) -> Result<Option<(String, bool)>, Fail> {
            Ok(Some((path.to_string(), true)))
        }

        fn make(&mut self, place: &String) -> Result<(), Fail> {
            let is_free = self.done.iter().any(|done| done == self.frees);
            self.done.push(format!("make {place}"));
            if is_free { Ok(()) } else { Err(util::fail(format!("{place}: full"))) }
        }

        fn prune(&mut self, place: &String) -> Result<(), Fail> {
            self.done.push(format!("prune {place}"));
            Ok(())
        }

        fn make_room(&mut self, places: &[String]) -> Result<(), Fail> {
            self.done.push(format!("room {}", places.join(" ")));
            Ok(())
        }
    }

    #[test]
    fn a_place_whose_snapshot_cannot_be_made_is_pruned_and_gets_room_then_tries_again() {
        let paths = ["/a".to_string(), "/b".to_string()];
        let mut told = Told::default();
        let mut disks = Full { frees: "room /a /b", ..Full::default() };
        assert!(round_on(&mut disks, &paths, &mut told));
        let expected =
            ["make /a", "prune /a", "make /b", "prune /b", "room /a /b", "make /a", "make /b"];
        assert_eq!(disks.done, expected);
        // One that still cannot be made is told of.
        let mut disks = Full { frees: "never", ..Full::default() };
        assert!(!round_on(&mut disks, &paths, &mut told));
        assert_eq!(told.0.len(), 2);
    }

    #[test]
    fn a_failure_is_told_once_until_it_ends() {
        let mut told = Told::default();
        let failed = |words: &str| Err(util::fail(words.to_string()));
        assert!(!told.hear("/a", failed("a: not found")));
        assert!(!told.hear("/a", failed("a: not found")));
        assert_eq!(told.0, [("/a".to_string(), "a: not found".to_string())]);
        assert!(told.hear("/a", Ok(())));
        assert!(told.0.is_empty());
    }
}
