// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When the screen tint is to show: the hours a person set for it
//! (`tint.from` and `tint.to` in windowd.json(5), ADR 1171) against the
//! clock on the wall.
//!
//! windowd asks at the settings, at the unlock and at each time the
//! answer was to change, and sleeps in between: the next time is a
//! deadline of [`Desktop::due`](crate::desktop::Desktop::due), so a
//! desktop at rest wakes for nothing else. A change of the clock in
//! between is met at the next such time, when the answer is worked out
//! again from the clock. A change of the time zone's offset (daylight
//! saving time) before the next time is counted in ([`wait`]): the
//! hours begin when the wall clock says, and a beginning or end the
//! change skips over comes as the offset changes.
//!
//! It writes no log line. The boot test `desktop-seeing` turns the tint
//! on, at half warmth and with hours that hold no time of the day, and
//! compares the screen with what the host works out.

use std::time::{SystemTime, UNIX_EPOCH};

use sysapi::time::{local, utc_offset};

/// The seconds in a day on the wall clock.
const DAY: u32 = 24 * 60 * 60;

/// Whether the tint is to show at some second of the day, and how long
/// until that changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Within {
    /// Whether the second is within the hours.
    pub on: bool,
    /// The seconds until the hours begin or end next, 1 to a day, or
    /// none if they never do.
    pub change_in: Option<u32>,
}

/// Whether the hours that begin at minute `from` of the day and end at
/// minute `to`, which is the next day's if it is the earlier, hold
/// `second` of the day.
///
/// The hours include their beginning and not their end. Hours that
/// begin when they end are never.
pub fn within(from: u16, to: u16, second: u32) -> Within {
    if from == to {
        return Within { on: false, change_in: None };
    }
    let (from, to) = (u32::from(from) * 60, u32::from(to) * 60);
    let on = if from < to { (from..to).contains(&second) } else { second >= from || second < to };
    let next = if on { to } else { from };
    Within { on, change_in: Some((next + DAY - second) % DAY) }
}

/// How many seconds to wait for the wall clock to read `change` seconds
/// more than it does now, where `shift(ahead)` is how much the time
/// zone's offset will have grown `ahead` seconds from now.
///
/// An offset that grows before then (spring) brings the time sooner, and
/// one that shrinks (autumn) later. Where it grows past the time, which
/// the wall clock then never reads, the wait ends as it changes, the
/// first second the time has passed.
fn wait(change: u32, shift: impl Fn(i64) -> i64) -> u64 {
    let change = i64::from(change);
    let grown = shift(change);
    if grown == 0 {
        return change as u64;
    }
    let sooner = change - grown;
    if sooner > 0 && shift(sooner) == grown {
        return sooner as u64;
    }
    // The first second at which the offset has changed, which is no
    // later than the time.
    let (mut before, mut after) = (0, change);
    while after - before > 1 {
        let middle = before + (after - before) / 2;
        if shift(middle) == 0 { before = middle } else { after = middle }
    }
    after as u64
}

/// What [`shows`] works out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shows {
    /// Whether the tint is to show now.
    pub now: bool,
    /// When the monotonic clock reads the time that changes that, in
    /// nanoseconds.
    pub until_ns: Option<u64>,
}

/// Whether a tint with `hours` (minutes of the day it begins and ends
/// at), if it has any, is to show at `now_ns` on the monotonic clock.
///
/// Without hours it shows. So it does if the wall clock cannot be read,
/// since the person turned it on.
pub fn shows(hours: Option<(u16, u16)>, now_ns: u64) -> Shows {
    let always = Shows { now: true, until_ns: None };
    let Some((from, to)) = hours else { return always };
    let Ok(since) = SystemTime::now().duration_since(UNIX_EPOCH) else { return always };
    let Ok(seconds) = i64::try_from(since.as_secs()) else { return always };
    let Ok(civil) = local(seconds) else { return always };
    let second = civil.hour * 3600 + civil.minute * 60 + civil.second.min(59);
    let Within { on, change_in } = within(from, to, second);
    let offset_now = utc_offset(seconds).ok().map(i64::from);
    let shift = |ahead: i64| match (offset_now, utc_offset(seconds + ahead)) {
        (Some(now), Ok(then)) => i64::from(then) - now,
        _ => 0,
    };
    let until_ns = change_in.map(|change| {
        let wait = wait(change, shift).max(1);
        // The second began some part of a second ago.
        let begun = u64::from(since.subsec_nanos());
        now_ns + (wait * 1_000_000_000).saturating_sub(begun).max(1)
    });
    Shows { now: on, until_ns }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(hour: u32, minute: u32) -> u32 {
        hour * 3600 + minute * 60
    }

    #[test]
    fn hours_within_a_day_hold_their_beginning_and_not_their_end() {
        // 09:00 to 17:30.
        let (from, to) = (9 * 60, 17 * 60 + 30);
        assert_eq!(within(from, to, at(8, 59) + 59), Within { on: false, change_in: Some(1) });
        assert_eq!(within(from, to, at(9, 0)), Within { on: true, change_in: Some(at(8, 30)) });
        assert_eq!(within(from, to, at(17, 29) + 59), Within { on: true, change_in: Some(1) });
        let after = within(from, to, at(17, 30));
        assert_eq!(after, Within { on: false, change_in: Some(at(15, 30)) });
    }

    #[test]
    fn hours_across_midnight_hold_both_sides_of_it() {
        // 21:30 to 06:05.
        let (from, to) = (21 * 60 + 30, 6 * 60 + 5);
        assert_eq!(within(from, to, at(21, 29)), Within { on: false, change_in: Some(60) });
        assert_eq!(within(from, to, at(21, 30)), Within { on: true, change_in: Some(at(8, 35)) });
        assert_eq!(
            within(from, to, at(23, 59) + 59),
            Within { on: true, change_in: Some(at(6, 5) + 1) }
        );
        assert_eq!(within(from, to, 0), Within { on: true, change_in: Some(at(6, 5)) });
        assert_eq!(within(from, to, at(6, 4)), Within { on: true, change_in: Some(60) });
        assert_eq!(within(from, to, at(6, 5)), Within { on: false, change_in: Some(at(15, 25)) });
        assert_eq!(within(from, to, at(12, 0)), Within { on: false, change_in: Some(at(9, 30)) });
    }

    #[test]
    fn hours_from_midnight_to_midnight_are_never_and_have_no_next_time() {
        assert_eq!(within(0, 0, at(3, 0)), Within { on: false, change_in: None });
        assert_eq!(within(600, 600, at(10, 0)), Within { on: false, change_in: None });
    }

    #[test]
    fn the_next_time_is_always_within_a_day_and_after_now() {
        for (from, to) in [(0, 1), (1, 0), (1380, 360), (360, 1380), (0, 1439), (1439, 0)] {
            for second in (0..DAY).step_by(61).chain([0, DAY - 1]) {
                let Within { change_in, .. } = within(from, to, second);
                let change = change_in.unwrap();
                assert!((1..=DAY).contains(&change), "{from} {to} {second}: {change}");
                // At that time the answer is the other one.
                let then = (second + change) % DAY;
                assert_ne!(within(from, to, then).on, within(from, to, second).on);
            }
        }
    }

    /// An offset that changes by `by` seconds `at` seconds from now.
    fn changes(at: i64, by: i64) -> impl Fn(i64) -> i64 {
        move |ahead| if ahead >= at { by } else { 0 }
    }

    const HOUR: i64 = 3600;

    #[test]
    fn with_no_change_of_offset_the_wait_is_the_time() {
        assert_eq!(wait(5400, |_| 0), 5400);
        // A change after the time counts for nothing.
        assert_eq!(wait(5400, changes(6000, HOUR)), 5400);
    }

    #[test]
    fn in_spring_a_time_after_the_hour_skipped_comes_an_hour_sooner() {
        // At 01:00, 06:00 is wanted; at 02:00 the clock goes to 03:00.
        assert_eq!(wait(5 * 3600, changes(HOUR, HOUR)), 4 * 3600);
    }

    #[test]
    fn in_spring_a_time_within_the_hour_skipped_comes_as_the_clock_changes() {
        // At 01:00, 02:30 is wanted, which the wall clock never reads.
        assert_eq!(wait(5400, changes(HOUR, HOUR)), 3600);
        // A time just past the hour skipped is a second past the change.
        assert_eq!(wait(2 * 3600 + 1, changes(HOUR, HOUR)), HOUR as u64 + 1);
    }

    #[test]
    fn in_autumn_a_time_after_the_hour_repeated_comes_an_hour_later() {
        // At 00:30, 06:00 is wanted; at 02:00 the clock goes to 01:00.
        assert_eq!(wait(5 * 3600 + 1800, changes(5400, -HOUR)), 6 * 3600 + 1800);
        // A time within the hour repeated comes the first time.
        assert_eq!(wait(3600, changes(5400, -HOUR)), 3600);
    }

    #[test]
    fn a_tint_with_no_hours_shows_and_has_no_next_time() {
        assert_eq!(shows(None, 5), Shows { now: true, until_ns: None });
    }

    #[test]
    fn the_next_time_is_a_deadline_on_the_monotonic_clock_within_a_day() {
        let shown = shows(Some((0, 1)), 1_000);
        let until = shown.until_ns.unwrap();
        assert!(until > 1_000 && until <= 1_000 + (u64::from(DAY) + 3600) * 1_000_000_000);
        assert_eq!(shows(Some((60, 60)), 1_000), Shows { now: false, until_ns: None });
    }
}
