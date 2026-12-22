// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The battery on the sign-in, lock and secure screens and in the
//! sessions (ADR 1136).
//!
//! sessiond reads the batteries and adapters as `hardware power` does,
//! through the `supplies` library, whenever the kernel's count of their
//! changes, _/kernel/supply_changes_, moves: an adapter went online or
//! offline, a battery's status or whole percent changed. While a battery
//! charges or discharges it reads them every [`READ_EVERY`] as well, so
//! that the time left, averaged over two minutes of readings, follows
//! the power drawn.
//!
//! What a reading changed is a [`Changed`]: the charger plugged in or
//! pulled, which the on-screen level shows, and a warning when the
//! battery runs down to 10% and to 5%, once each until it charges again.
//! Without the count's file the batteries are read on the timer alone,
//! and the log says so once.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::{Path, PathBuf};

use supplies::{Charge, Estimate, LOW, State, VERY_LOW, words};

/// How often the batteries are read while one charges or discharges, in
/// nanoseconds.
pub const READ_EVERY: u64 = 60_000_000_000;

/// The warnings given since the battery last charged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Warned {
    #[default]
    None,
    Low,
    VeryLow,
}

/// What a reading changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    /// The charger was plugged in, or pulled for `false`.
    pub plugged: Option<bool>,
    /// The battery ran down to this percent: the person is warned.
    pub warn: Option<u8>,
}

/// The machine's batteries, as sessiond keeps up with them.
#[derive(Debug)]
pub struct Battery {
    /// The folder of the power supplies.
    root: PathBuf,
    /// The kernel's count of the supplies' changes; none without it.
    changes: Option<File>,
    charge: Option<Charge>,
    estimate: Estimate,
    warned: Warned,
    /// When the batteries are next read on the timer.
    read_at: Option<u64>,
}

impl Battery {
    /// The batteries in `root`, followed through the count of changes
    /// at `changes`, read first at `now`.
    pub fn open(root: &Path, changes: &Path, now: u64) -> Battery {
        let changes = File::open(changes)
            .inspect_err(|err| {
                eprintln!(
                    "sessiond: {}: {err}; the batteries are read every minute while they \
                     charge or discharge",
                    changes.display()
                );
            })
            .ok();
        let mut battery = Battery {
            root: root.to_owned(),
            changes,
            charge: None,
            estimate: Estimate::new(),
            warned: Warned::None,
            read_at: None,
        };
        battery.read(now);
        battery
    }

    /// The count's file, to wait on.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.changes.as_ref().map(AsFd::as_fd)
    }

    /// When the batteries are next read on the timer.
    pub fn due(&self) -> Option<u64> {
        self.read_at
    }

    /// Reads the batteries at `now`, after the count moved or the timer
    /// came, and says what changed.
    pub fn read(&mut self, now: u64) -> Changed {
        self.note_count();
        let charge = supplies::charge(&self.root);
        let (changed, warned) = compare(self.charge.as_ref(), charge.as_ref(), self.warned);
        self.warned = warned;
        if let Some(charge) = &charge {
            self.estimate.add(now, charge);
        }
        let moving =
            charge.is_some_and(|c| matches!(c.state, State::Charging | State::Discharging));
        self.read_at = moving.then(|| now.saturating_add(READ_EVERY));
        self.charge = charge;
        changed
    }

    /// Reads the count, so that the next wait ends for a change made from
    /// here on.
    fn note_count(&mut self) {
        let Some(file) = &mut self.changes else { return };
        match file.read(&mut [0u8; 32]) {
            Ok(_) => {}
            Err(err)
                if matches!(err.kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock) => {
            }
            // A count that cannot be read leaves the file readable, and
            // every wait would end at once.
            Err(err) => {
                eprintln!(
                    "sessiond: {}: {err}; the batteries are read on a timer",
                    supplies::CHANGES
                );
                self.changes = None;
            }
        }
    }

    /// Whether the machine runs on its battery.
    pub fn on_battery(&self) -> bool {
        self.charge.is_some_and(|charge| !charge.on_mains)
    }

    /// The percent left, while the machine runs on its battery and that
    /// is at most `critical`, 0 for never.
    pub fn almost_empty(&self, critical: u8) -> Option<u8> {
        let empty = |charge: &Charge| {
            !charge.on_mains && charge.state != State::Charging && charge.percent <= critical
        };
        self.charge.filter(|charge| critical > 0 && empty(charge)).map(|charge| charge.percent)
    }

    /// The charge, on a machine with a battery.
    pub fn charge(&self) -> Option<Charge> {
        self.charge
    }

    /// How long the charge lasts, or how long until it is full, at
    /// `now`, once the power drawn is steady.
    pub fn seconds(&self, now: u64) -> Option<u64> {
        self.charge.and_then(|charge| self.estimate.seconds(now, &charge))
    }

    /// The words of the window list and of the on-screen level at
    /// `now`: `On battery, 72%, about 3 h 10 min left`; empty with no
    /// battery.
    pub fn words(&self, now: u64) -> String {
        self.charge.map_or_else(String::new, |charge| words::level(&charge, self.seconds(now)))
    }

    /// The percent the person is to be warned of while the battery runs
    /// low, as a window server that comes up is told: none while it has
    /// charge enough or charges.
    pub fn warning(&self) -> Option<u8> {
        self.charge.filter(|charge| due(charge) != Warned::None).map(|charge| charge.percent)
    }

    /// The battery in the corner of sessiond's screens at `now`.
    pub fn corner(&self, now: u64) -> Option<session_screens::view::Battery> {
        let charge = self.charge?;
        Some(session_screens::view::Battery {
            percent: charge.percent,
            charging: charge.state == State::Charging,
            words: words::screen(&charge, self.seconds(now)),
        })
    }
}

/// What the reading `after` changed since `before`, with the warnings
/// `warned` since the battery last charged; and the warnings given then.
fn compare(before: Option<&Charge>, after: Option<&Charge>, warned: Warned) -> (Changed, Warned) {
    let plugged = match (before, after) {
        (Some(before), Some(after)) if before.on_mains != after.on_mains => Some(after.on_mains),
        _ => None,
    };
    // Only the mains starts the warnings afresh: a percent that bounces
    // back over 10, or firmware that says for a moment that the battery
    // does nothing, is warned of no more.
    let Some(after) = after.filter(|after| !after.on_mains) else {
        return (Changed { plugged, warn: None }, Warned::None);
    };
    let due = due(after);
    let warn = (due > warned).then_some(after.percent);
    (Changed { plugged, warn }, warned.max(due))
}

/// The warning the charge `charge` calls for.
fn due(charge: &Charge) -> Warned {
    if charge.on_mains || charge.state != State::Discharging {
        Warned::None
    } else if charge.percent <= VERY_LOW {
        Warned::VeryLow
    } else if charge.percent <= LOW {
        Warned::Low
    } else {
        Warned::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn charge(percent: u8, state: State, on_mains: bool) -> Charge {
        Charge { percent, state, on_mains, energy_uwh: None, full_uwh: None, power_uw: None }
    }

    fn discharging(percent: u8) -> Charge {
        charge(percent, State::Discharging, false)
    }

    #[test]
    fn plugging_and_pulling_the_charger_is_said_and_a_battery_that_comes_is_not() {
        let on = charge(72, State::Charging, true);
        let off = discharging(72);
        let (changed, _) = compare(Some(&on), Some(&off), Warned::None);
        assert_eq!(changed, Changed { plugged: Some(false), warn: None });
        let (changed, _) = compare(Some(&off), Some(&on), Warned::None);
        assert_eq!(changed.plugged, Some(true));
        assert_eq!(compare(None, Some(&on), Warned::None).0.plugged, None);
        assert_eq!(compare(Some(&on), Some(&on), Warned::None).0, Changed::default());
    }

    #[test]
    fn the_person_is_warned_at_10_and_at_5_percent_once_each() {
        let mut warned = Warned::None;
        let mut warnings = Vec::new();
        let mut before = discharging(12);
        for percent in [11, 10, 9, 8, 6, 5, 4, 3] {
            let after = discharging(percent);
            let (changed, now) = compare(Some(&before), Some(&after), warned);
            warnings.extend(changed.warn);
            (before, warned) = (after, now);
        }
        assert_eq!(warnings, [10, 5]);
    }

    #[test]
    fn a_battery_found_very_low_is_warned_urgently_at_once() {
        let (changed, warned) = compare(None, Some(&discharging(4)), Warned::None);
        assert_eq!((changed.warn, warned), (Some(4), Warned::VeryLow));
    }

    #[test]
    fn charging_again_starts_the_warnings_afresh() {
        let low = discharging(9);
        let (_, warned) = compare(None, Some(&low), Warned::None);
        assert_eq!(warned, Warned::Low);
        // Plugged in, it is warned of nothing, and pulled again at the
        // same charge it is warned again.
        let charging = charge(9, State::Charging, true);
        let (changed, warned) = compare(Some(&low), Some(&charging), warned);
        assert_eq!((changed.warn, warned), (None, Warned::None));
        let (changed, _) = compare(Some(&charging), Some(&low), warned);
        assert_eq!(changed.warn, Some(9));
        // A battery that holds its charge on the mains is warned of nothing.
        let held = charge(8, State::NotCharging, true);
        assert_eq!(compare(None, Some(&held), Warned::None).0.warn, None);
    }

    #[test]
    fn a_charge_that_bounces_back_over_10_percent_is_not_warned_again() {
        let mut warned = Warned::None;
        let mut warnings = Vec::new();
        let mut before = discharging(11);
        let readings = [
            discharging(10),
            discharging(11),
            charge(11, State::NotCharging, false),
            discharging(10),
            discharging(9),
        ];
        for after in readings {
            let (changed, now) = compare(Some(&before), Some(&after), warned);
            warnings.extend(changed.warn);
            (before, warned) = (after, now);
        }
        assert_eq!(warnings, [10]);
    }

    #[test]
    fn the_batteries_are_read_on_the_timer_only_while_one_charges_or_discharges() {
        let folder = std::env::temp_dir().join(format!("sessiond-battery-{}", std::process::id()));
        let bat = folder.join("BAT0");
        std::fs::create_dir_all(&bat).unwrap();
        let write = |status: &str| {
            for (file, value) in
                [("type", "Battery"), ("status", status), ("capacity", "72"), ("present", "1")]
            {
                std::fs::write(bat.join(file), value).unwrap();
            }
        };
        write("Discharging");
        let mut battery = Battery::open(&folder, &folder.join("no-such-count"), 5);
        assert_eq!(battery.due(), Some(5 + READ_EVERY));
        assert!(battery.on_battery() && battery.waited_on().is_none());
        assert_eq!(battery.words(5), "On battery, 72%");
        let empty = [battery.almost_empty(71), battery.almost_empty(72), battery.almost_empty(0)];
        assert_eq!(empty, [None, Some(72), None]);
        write("Full");
        battery.read(10);
        assert_eq!(battery.due(), None);
        assert_eq!(battery.almost_empty(72), None);
        let corner = battery.corner(10).unwrap();
        assert_eq!((corner.percent, corner.charging), (72, false));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
