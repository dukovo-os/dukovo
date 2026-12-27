// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When each timer of the app is due (sections 18.2 and 18.6 of the
//! design).
//!
//! Every time here is on the wall clock. `every` fires at once when it
//! starts, then at each whole interval of the person's local clock, so
//! two apps with a timer each wake the machine once; `at` fires once.
//! Nothing is queued: a timer that is late, because the machine slept or
//! the app was busy, fires once and goes on from the present. A timer
//! whose component nobody can see waits, and fires once when it is seen.
//!
//! The loop sleeps until [`Timers::next`]. On battery that is as late as
//! a timer's tolerance allows, at the roundest moment within it, which
//! other apps' timers choose too. A timer that fires at the wrong moment:
//! `next` is where its time comes from.

use std::time::Duration;

use crate::DateTime;
use crate::ids::Address;
use crate::subscription::{Options, SubscriptionIdentity, What};
use crate::time::TimeZone;

/// The most of a timer's wait that it may be late by, when the app does
/// not say: a hundredth, and a second at most.
const TOLERANCE_SHARE: u32 = 100;
const TOLERANCE_MOST: Duration = Duration::from_secs(1);

/// The moments timers join at on battery, the roundest first: whole
/// minutes, then parts of one, then parts of a second.
const ROUND: [Duration; 7] = [
    Duration::from_secs(60),
    Duration::from_secs(30),
    Duration::from_secs(10),
    Duration::from_secs(5),
    Duration::from_secs(1),
    Duration::from_millis(500),
    Duration::from_millis(100),
];

/// When a timer fires next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Due {
    /// At the next look.
    Now,
    At(DateTime),
    /// An `at` that fired.
    Never,
}

#[derive(Debug)]
struct Timer {
    owner: Address,
    identity: SubscriptionIdentity,
    options: Options,
    due: Due,
    /// How late it may be, for the wait it is on now.
    late: Duration,
    /// Its component cannot be seen.
    paused: bool,
}

/// The app's timers, in the order they started.
#[derive(Debug, Default)]
pub(super) struct Timers {
    timers: Vec<Timer>,
    /// The last look at the clock, which only a clock that was set back
    /// comes before.
    looked: Option<DateTime>,
}

impl Timers {
    /// Starts `owner`'s timer `identity` at `now`.
    pub(super) fn start(
        &mut self,
        owner: Address,
        identity: SubscriptionIdentity,
        options: Options,
        now: DateTime,
    ) {
        let due = match identity.what {
            What::Every(_) => Due::Now,
            What::At(time) => Due::At(time),
            What::After(delay) => now.checked_add(delay).map_or(Due::Never, Due::At),
            _ => return,
        };
        let mut timer =
            Timer { owner, identity, options, due, late: Duration::ZERO, paused: false };
        timer.allow(now);
        self.timers.push(timer);
    }

    /// Gives `owner`'s timer `identity` the options its component's last
    /// look asked for.
    pub(super) fn keep(
        &mut self,
        owner: Address,
        identity: &SubscriptionIdentity,
        options: Options,
        now: DateTime,
    ) {
        let found = self
            .timers
            .iter_mut()
            .find(|timer| timer.owner == owner && timer.identity == *identity);
        if let Some(timer) = found
            && timer.options != options
        {
            timer.options = options;
            timer.allow(now);
            // One that is to go on unseen starts again at once.
            timer.pause(timer.paused && !options.background);
        }
    }

    pub(super) fn stop(&mut self, owner: Address, identity: &SubscriptionIdentity) {
        self.timers.retain(|timer| timer.owner != owner || timer.identity != *identity);
    }

    /// The timers whose time has come at `now`, the earliest first, each
    /// set to its next time. Those whose owner is not `seen` wait, unless
    /// they go on in the background.
    pub(super) fn due(
        &mut self,
        now: DateTime,
        zone: TimeZone,
        seen: impl Fn(Address) -> bool,
    ) -> Vec<(Address, SubscriptionIdentity)> {
        if self.looked.replace(now).is_some_and(|looked| now < looked) {
            self.clock_changed();
        }
        let mut due = Vec::new();
        for timer in &mut self.timers {
            timer.pause(!timer.options.background && !seen(timer.owner));
            if let Some(since) = timer.time(now).filter(|time| *time <= now && !timer.paused) {
                due.push((since, timer.owner, timer.identity.clone()));
                timer.go_on(now, zone);
            }
        }
        // Stable, so timers of one moment keep the order they started in.
        due.sort_by_key(|(since, ..)| *since);
        due.into_iter().map(|(_, owner, identity)| (owner, identity)).collect()
    }

    /// Whether a timer that just started waits for a look.
    pub(super) fn has_new(&self) -> bool {
        self.timers.iter().any(|timer| timer.due == Due::Now && !timer.paused)
    }

    /// The clock was set, or the zone changed: each `every` fires once,
    /// and counts from the new time. So does each `after` that still waits,
    /// whose time was worked out from the old one.
    pub(super) fn clock_changed(&mut self) {
        for timer in &mut self.timers {
            let waits = matches!(timer.identity.what, What::After(_)) && timer.due != Due::Never;
            if waits || matches!(timer.identity.what, What::Every(_)) {
                timer.due = Due::Now;
            }
        }
    }

    /// When the first timer fires, if one will; `saving` spends each
    /// one's tolerance to fire with others.
    pub(super) fn next(&self, now: DateTime, saving: bool) -> Option<DateTime> {
        let time = |timer: &Timer| {
            let time = timer.time(now)?;
            Some(if saving { joined(time, timer.late) } else { time })
        };
        self.timers.iter().filter(|timer| !timer.paused).filter_map(time).min()
    }
}

impl Timer {
    fn time(&self, now: DateTime) -> Option<DateTime> {
        match self.due {
            Due::Now => Some(now),
            Due::At(time) => Some(time),
            Due::Never => None,
        }
    }

    fn pause(&mut self, paused: bool) {
        let shown = self.paused && !paused;
        if shown && matches!(self.identity.what, What::Every(_)) {
            self.due = Due::Now;
        }
        self.paused = paused;
    }

    /// Sets the time after the one it fires for at `now`.
    fn go_on(&mut self, now: DateTime, zone: TimeZone) {
        self.due = match self.identity.what {
            What::Every(interval) => {
                let next = match self.due {
                    _ if !self.options.precise => boundary(now, interval, zone),
                    // Counted from its last time, unless it missed some.
                    Due::At(time) => time.checked_add(interval).filter(|next| *next > now),
                    Due::Now | Due::Never => None,
                };
                next.or_else(|| now.checked_add(interval)).map_or(Due::Never, Due::At)
            }
            _ => Due::Never,
        };
        self.allow(now);
    }

    /// Works out how late it may be, from `now` on.
    fn allow(&mut self, now: DateTime) {
        self.late = match (self.options, self.due) {
            (Options { precise: true, .. }, _) => Duration::ZERO,
            (Options { tolerance: Some(late), .. }, _) => late,
            (_, Due::At(time)) => {
                let wait = match self.identity.what {
                    What::Every(interval) => interval,
                    _ => time.since(now),
                };
                (wait / TOLERANCE_SHARE).min(TOLERANCE_MOST)
            }
            _ => Duration::ZERO,
        };
    }
}

/// The first whole `interval` of the local clock in `zone` after `now`: a
/// multiple of it since the start of 1970 there, so an interval that
/// divides a day falls on its whole minutes or hours, also past a change
/// to or from summer time.
fn boundary(now: DateTime, interval: Duration, zone: TimeZone) -> Option<DateTime> {
    let interval = i128::try_from(interval.as_nanos()).ok().filter(|nanos| *nanos > 0)?;
    let ahead = |at: DateTime| i128::from(at.offset_seconds_in(zone)) * 1_000_000_000;
    let past = |at: DateTime| (at.nanoseconds() + ahead(at)).rem_euclid(interval);
    let after = |left: i128| now.checked_add(Duration::from_nanos(u64::try_from(left).ok()?));
    let left = interval - past(now);
    let found = after(left)?;
    if past(found) == 0 {
        return Some(found);
    }
    // The local clock is set before then, so the boundary comes as much
    // earlier or later. One that it skips is where the clock is set.
    let moved = after(left + ahead(now) - ahead(found));
    moved.filter(|moved| *moved > now && past(*moved) == 0).or(Some(found))
}

/// The roundest moment from `time` to `late` after it, or `time` itself.
fn joined(time: DateTime, late: Duration) -> DateTime {
    let last = time.checked_add(late).unwrap_or(time);
    ROUND
        .into_iter()
        .filter_map(|round| {
            let round = i128::try_from(round.as_nanos()).ok()?;
            let past = time.nanoseconds().rem_euclid(round);
            let wait = if past == 0 { 0 } else { round - past };
            time.checked_add(Duration::from_nanos(u64::try_from(wait).ok()?))
        })
        .find(|moment| *moment <= last)
        .unwrap_or(time)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::InstanceId;

    fn at(text: &str) -> DateTime {
        text.parse().unwrap()
    }

    fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    fn identity(what: What) -> SubscriptionIdentity {
        SubscriptionIdentity::of(what)
    }

    /// The timers with one that follows `what`, as of `now`, and its
    /// owner.
    fn one(what: What, options: Options, now: DateTime) -> (Timers, Address) {
        let owner = Address::Instance(InstanceId::new());
        let mut timers = Timers::default();
        timers.start(owner, identity(what), options, now);
        (timers, owner)
    }

    /// How many timers are due at `now` in `zone`, all of them seen.
    fn fired(timers: &mut Timers, now: DateTime, zone: TimeZone) -> usize {
        timers.due(now, zone, |_| true).len()
    }

    #[test]
    fn every_fires_at_once_and_then_as_the_clock_reaches_whole_intervals() {
        let start = at("2026-12-22T10:00:42.5Z");
        let (mut timers, _) = one(What::Every(seconds(60)), Options::default(), start);
        assert!(timers.has_new());
        assert_eq!(timers.next(start, false), Some(start));
        assert_eq!(fired(&mut timers, start, TimeZone::UTC), 1);
        assert!(!timers.has_new());
        assert_eq!(timers.next(start, false), Some(at("2026-12-22T10:01:00Z")));
        assert_eq!(fired(&mut timers, at("2026-12-22T10:00:59.999Z"), TimeZone::UTC), 0);
        assert_eq!(fired(&mut timers, at("2026-12-22T10:01:00.004Z"), TimeZone::UTC), 1);
        assert_eq!(timers.next(start, false), Some(at("2026-12-22T10:02:00Z")));
    }

    #[test]
    fn a_day_s_timer_stays_at_midnight_when_the_clocks_change() {
        let paris = TimeZone::named("Europe/Paris").unwrap();
        let next = |now: &str, hours: u64| boundary(at(now), seconds(hours * 3600), paris).unwrap();
        // Summer time begins on March 29, 2026, and ends on October 25.
        assert_eq!(next("2026-03-28T23:00:00Z", 24), at("2026-03-29T22:00:00Z"));
        assert_eq!(next("2026-10-24T22:00:00Z", 24), at("2026-10-25T23:00:00Z"));
        assert_eq!(next("2026-03-28T23:00:00Z", 4), at("2026-03-29T02:00:00Z"));
        // Two o'clock is skipped: three, as the clock is set, is next.
        assert_eq!(next("2026-03-28T23:00:00Z", 2), at("2026-03-29T01:00:00Z"));
        assert_eq!(next("2026-10-25T00:30:00Z", 1), at("2026-10-25T01:00:00Z"));
    }

    #[test]
    fn a_timer_asked_to_go_on_unseen_fires_at_once() {
        let start = at("2026-12-22T10:00:42Z");
        let every = What::Every(seconds(60));
        let (mut timers, owner) = one(every, Options::default(), start);
        assert_eq!(timers.due(start, TimeZone::UTC, |_| false), []);
        assert_eq!(timers.next(start, false), None);
        let background = Options { background: true, ..Options::default() };
        timers.keep(owner, &identity(What::Every(seconds(60))), background, start);
        assert_eq!(timers.due(start, TimeZone::UTC, |_| false).len(), 1);
        assert_eq!(timers.next(start, false), Some(at("2026-12-22T10:01:00Z")));
    }

    #[test]
    fn a_long_interval_falls_on_the_whole_hours_of_the_person_s_own_clock() {
        // Kolkata is five and a half hours ahead: 10:12 UTC is 15:42 there.
        let kolkata = TimeZone::named("Asia/Kolkata").unwrap();
        let start = at("2026-12-22T10:12:00Z");
        let (mut timers, _) = one(What::Every(seconds(3600)), Options::default(), start);
        assert_eq!(fired(&mut timers, start, kolkata), 1);
        assert_eq!(timers.next(start, false), Some(at("2026-12-22T10:30:00Z")));
        let (mut timers, _) = one(What::Every(seconds(24 * 3600)), Options::default(), start);
        assert_eq!(fired(&mut timers, start, kolkata), 1);
        assert_eq!(timers.next(start, false), Some(at("2026-12-22T18:30:00Z")), "midnight there");
    }

    #[test]
    fn what_a_sleeping_machine_missed_comes_once() {
        let start = at("2026-12-22T10:00:00Z");
        for precise in [false, true] {
            let options = Options { precise, ..Options::default() };
            let (mut timers, _) = one(What::Every(seconds(1)), options, start);
            assert_eq!(fired(&mut timers, start, TimeZone::UTC), 1);
            let woke = at("2026-12-22T17:30:00.25Z");
            assert_eq!(fired(&mut timers, woke, TimeZone::UTC), 1, "precise: {precise}");
            assert_eq!(fired(&mut timers, woke, TimeZone::UTC), 0);
            let next = if precise { "2026-12-22T17:30:01.25Z" } else { "2026-12-22T17:30:01Z" };
            assert_eq!(timers.next(woke, false), Some(at(next)));
        }
    }

    #[test]
    fn a_precise_timer_counts_from_its_start_without_drifting() {
        let start = at("2026-12-22T10:00:00.3Z");
        let options = Options { precise: true, ..Options::default() };
        let (mut timers, _) = one(What::Every(seconds(1)), options, start);
        assert_eq!(fired(&mut timers, start, TimeZone::UTC), 1);
        // The loop came a little late, which the next time does not add to.
        assert_eq!(fired(&mut timers, at("2026-12-22T10:00:01.31Z"), TimeZone::UTC), 1);
        assert_eq!(timers.next(start, false), Some(at("2026-12-22T10:00:02.3Z")));
        // Nor does it wait for others to save power.
        assert_eq!(timers.next(start, true), Some(at("2026-12-22T10:00:02.3Z")));
    }

    #[test]
    fn at_fires_once_and_at_once_for_a_time_that_has_passed() {
        let start = at("2026-12-22T10:00:00Z");
        let due = at("2026-12-22T10:00:09Z");
        let (mut timers, _) = one(What::At(due), Options::default(), start);
        assert!(!timers.has_new());
        assert_eq!(fired(&mut timers, start, TimeZone::UTC), 0);
        assert_eq!(timers.next(start, false), Some(due));
        assert_eq!(fired(&mut timers, due, TimeZone::UTC), 1);
        assert_eq!(timers.next(due, false), None);
        assert_eq!(fired(&mut timers, due, TimeZone::UTC), 0);
        let (mut timers, _) = one(What::At(at("2020-01-01T00:00:00Z")), Options::default(), start);
        assert_eq!(timers.next(start, false), Some(at("2020-01-01T00:00:00Z")));
        assert_eq!(fired(&mut timers, start, TimeZone::UTC), 1);
    }

    #[test]
    fn after_fires_once_when_it_has_waited_and_not_before() {
        let start = at("2026-12-22T10:00:00Z");
        let (mut timers, owner) = one(What::After(seconds(3)), Options::default(), start);
        assert!(!timers.has_new());
        assert_eq!(fired(&mut timers, at("2026-12-22T10:00:02.9Z"), TimeZone::UTC), 0);
        // Each view asks for it again, which does not begin it anew.
        let asked = at("2026-12-22T10:00:02Z");
        timers.keep(owner, &identity(What::After(seconds(3))), Options::default(), asked);
        assert_eq!(timers.next(asked, false), Some(at("2026-12-22T10:00:03Z")));
        assert_eq!(fired(&mut timers, at("2026-12-22T10:00:03Z"), TimeZone::UTC), 1);
        assert_eq!(timers.next(at("2026-12-22T10:00:03Z"), false), None);
    }

    #[test]
    fn a_clock_that_is_set_ends_the_wait_of_after_and_does_not_repeat_one_that_came() {
        let start = at("2026-12-22T10:00:00Z");
        let (mut timers, _) = one(What::After(seconds(3)), Options::default(), start);
        // An hour back: by the clock there would be an hour to wait.
        let set = at("2026-12-22T09:00:01Z");
        timers.clock_changed();
        assert_eq!(fired(&mut timers, set, TimeZone::UTC), 1);
        timers.clock_changed();
        assert_eq!(fired(&mut timers, set, TimeZone::UTC), 0);
    }

    #[test]
    fn timers_due_together_fire_the_earliest_first_and_then_in_their_order() {
        let start = at("2026-12-22T10:00:00Z");
        let owner = Address::Instance(InstanceId::new());
        let mut timers = Timers::default();
        let times = ["2026-12-22T10:00:05Z", "2026-12-22T10:00:01Z", "2026-12-22T10:00:03Z"];
        for time in times {
            timers.start(owner, identity(What::At(at(time))), Options::default(), start);
        }
        let due = timers.due(at("2026-12-22T10:01:00Z"), TimeZone::UTC, |_| true);
        let due: Vec<What> = due.into_iter().map(|(_, identity)| identity.what).collect();
        assert_eq!(due, [1, 2, 0].map(|index: usize| What::At(at(times[index]))));
    }

    #[test]
    fn a_timer_nobody_can_see_waits_and_fires_once_when_it_shows() {
        let start = at("2026-12-22T10:00:00Z");
        let (mut timers, _) = one(What::Every(seconds(1)), Options::default(), start);
        assert_eq!(fired(&mut timers, start, TimeZone::UTC), 1);
        let hidden = at("2026-12-22T10:00:01Z");
        assert_eq!(timers.due(hidden, TimeZone::UTC, |_| false).len(), 0);
        assert_eq!(timers.next(hidden, false), None, "it wakes nothing while it waits");
        // It shows between two whole seconds, and is right at once.
        let shown = at("2026-12-22T10:00:07.5Z");
        assert_eq!(fired(&mut timers, shown, TimeZone::UTC), 1);
        assert_eq!(timers.next(shown, false), Some(at("2026-12-22T10:00:08Z")));
        // One that goes on in the background never waits.
        let options = Options { background: true, ..Options::default() };
        let (mut timers, _) = one(What::Every(seconds(1)), options, start);
        assert_eq!(timers.due(start, TimeZone::UTC, |_| false).len(), 1);
        assert_eq!(timers.due(hidden, TimeZone::UTC, |_| false).len(), 1);
    }

    #[test]
    fn a_clock_set_back_fires_every_once_and_leaves_at_its_time() {
        let start = at("2026-12-22T10:00:00Z");
        let (mut timers, owner) = one(What::Every(seconds(60)), Options::default(), start);
        let due = at("2026-12-22T10:00:30Z");
        timers.start(owner, identity(What::At(due)), Options::default(), start);
        assert_eq!(fired(&mut timers, start, TimeZone::UTC), 1);
        let back = at("2026-12-20T08:15:20Z");
        assert_eq!(fired(&mut timers, back, TimeZone::UTC), 1);
        assert_eq!(timers.next(back, false), Some(at("2026-12-20T08:16:00Z")));
        timers.stop(owner, &identity(What::Every(seconds(60))));
        assert_eq!(timers.next(back, false), Some(due));
    }

    #[test]
    fn on_battery_a_timer_joins_the_roundest_moment_its_tolerance_reaches() {
        let start = at("2026-12-22T10:00:07Z");
        let late = |late| Options { tolerance: Some(late), ..Options::default() };
        let due = at("2026-12-22T10:04:31.2Z");
        for (options, joined) in [
            // A hundredth of four and a half minutes is over a second.
            (Options::default(), "2026-12-22T10:04:32Z"),
            (late(Duration::ZERO), "2026-12-22T10:04:31.2Z"),
            (late(Duration::from_millis(50)), "2026-12-22T10:04:31.2Z"),
            (late(Duration::from_millis(400)), "2026-12-22T10:04:31.5Z"),
            (late(seconds(4)), "2026-12-22T10:04:35Z"),
            (late(seconds(10)), "2026-12-22T10:04:40Z"),
            (late(seconds(120)), "2026-12-22T10:05:00Z"),
        ] {
            let (timers, _) = one(What::At(due), options, start);
            assert_eq!(timers.next(start, true), Some(at(joined)), "{options:?}");
            assert_eq!(timers.next(start, false), Some(due));
        }
        // One already on a round moment stays there.
        let due = at("2026-12-22T10:05:00Z");
        let (timers, _) = one(What::At(due), late(seconds(120)), start);
        assert_eq!(timers.next(start, true), Some(due));
    }

    #[test]
    fn other_options_take_hold_of_a_timer_that_runs() {
        let start = at("2026-12-22T10:00:00Z");
        let what = What::At(at("2026-12-22T10:00:31Z"));
        let (mut timers, owner) = one(what.clone(), Options::default(), start);
        let options = Options { tolerance: Some(seconds(30)), ..Options::default() };
        timers.keep(owner, &identity(what), options, start);
        assert_eq!(timers.next(start, true), Some(at("2026-12-22T10:01:00Z")));
    }
}
