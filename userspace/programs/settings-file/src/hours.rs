// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Hours of the day that a settings file names, against the clock on the
//! wall: those of the screen tint (`tint.from` and `tint.to` in
//! windowd.json(5), ADR 1171) and those in which a theme that goes by the
//! time of day is the light one (`look.light_from` and `look.dark_from`,
//! ADR 0871).
//!
//! A program asks [`WallClock::shows`] whether it is within the hours, and
//! sleeps until the time that says when that changes. A change of the time
//! zone's offset (daylight saving time) before then is counted in: the
//! hours begin when the wall clock says, and a beginning or end the change
//! skips over comes as the offset changes. What ends the sleep before is
//! the program's to hear: the clock is set (`sysapi::clock::Alarm`), the
//! computer woke, or the link of the time zone leads elsewhere
//! ([`Watched`](crate::Watched)), and it then asks again.
//!
//! The zone's rules are read from the file that the link leads to, by jiff.
//! The C library's are those of the zone it read first, for as long as the
//! program runs (ADR 1212).

use std::path::Path;
use std::time::SystemTime;

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// The seconds in a day on the wall clock.
const DAY: u32 = 24 * 60 * 60;

/// The nanoseconds in a second.
const SECOND_NS: u64 = 1_000_000_000;

/// The minute of the day at which a theme that goes by the time of day
/// becomes the light one, as built (`look.light_from`).
pub const LIGHT_FROM: u16 = 7 * 60;

/// The minute of the day at which it becomes the dark one, as built
/// (`look.dark_from`).
pub const DARK_FROM: u16 = 19 * 60;

/// The word of `look.theme` for the theme that goes by the time of day.
pub const BY_TIME: &str = "by-time";

/// The minute of the day that `text`, "HH:MM" on the 24-hour clock,
/// names.
#[must_use]
pub fn minute_of_day(text: &str) -> Option<u16> {
    let (hour, minute) = text.split_once(':')?;
    let two_digits = |part: &str| {
        let digits = part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit());
        digits.then(|| part.parse::<u16>().ok()).flatten()
    };
    let (hour, minute) = (two_digits(hour)?, two_digits(minute)?);
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

/// Whether the hours from minute `from` of the day to minute `to` hold the
/// minute `minute`, for a program that says how things are.
#[must_use]
pub fn holds(from: u16, to: u16, minute: u16) -> bool {
    within(from, to, u32::from(minute) * 60).on
}

/// Whether some second of the day is within hours, and how long until that
/// changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Within {
    /// Whether the second is within the hours.
    on: bool,
    /// The seconds until the hours begin or end next, 1 to a day, or
    /// none if they never do.
    change_in: Option<u32>,
}

/// Whether the hours that begin at minute `from` of the day and end at
/// minute `to`, which is the next day's if it is the earlier, hold
/// `second` of the day.
///
/// The hours include their beginning and not their end. Hours that
/// begin when they end are never.
fn within(from: u16, to: u16, second: u32) -> Within {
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

/// What [`WallClock::shows`] works out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shows {
    /// Whether it is within the hours.
    pub now: bool,
    /// When the monotonic clock reads the time that changes that, in
    /// nanoseconds.
    pub until_ns: Option<u64>,
}

impl Shows {
    /// What has no hours, and so holds at every time of the day.
    pub const ALWAYS: Shows = Shows { now: true, until_ns: None };
}

/// The clock on the wall where the computer is: the time of day in its time
/// zone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WallClock {
    zone: TimeZone,
}

impl Default for WallClock {
    fn default() -> WallClock {
        WallClock { zone: TimeZone::UTC }
    }
}

impl WallClock {
    /// The clock of a computer whose time zone is the one that `localtime`
    /// leads to: [`LOCALTIME`](crate::region::LOCALTIME), but for a test. A
    /// link that is missing, or leads to no time zone's file, is UTC, as it
    /// is for the C library.
    #[must_use]
    pub fn of(localtime: &Path) -> WallClock {
        let zone = std::fs::read(localtime).ok();
        let zone = zone.and_then(|rules| TimeZone::tzif("localtime", &rules).ok());
        zone.map_or_else(WallClock::default, |zone| WallClock { zone })
    }

    /// Whether it is within the hours that begin at the first and end at
    /// the second of `hours`, minutes of the day, when the monotonic clock
    /// reads `now_ns`. An end that is the earlier one is the next day's,
    /// and hours that begin when they end are never.
    #[must_use]
    pub fn shows(&self, hours: (u16, u16), now_ns: u64) -> Shows {
        // A clock that is set past what a calendar holds reads its first
        // second.
        let now = Timestamp::try_from(SystemTime::now()).unwrap_or(Timestamp::UNIX_EPOCH);
        self.shows_at(hours, now, now_ns)
    }

    /// As [`WallClock::shows`], at the moment `now`.
    fn shows_at(&self, (from, to): (u16, u16), now: Timestamp, now_ns: u64) -> Shows {
        let nanos = now.as_nanosecond();
        let second_ns = i128::from(SECOND_NS);
        let seconds = i64::try_from(nanos.div_euclid(second_ns)).unwrap_or_default();
        let offset = |seconds: i64| {
            let at = Timestamp::from_second(seconds).ok()?;
            Some(i64::from(self.zone.to_offset(at).seconds()))
        };
        let offset_now = offset(seconds).unwrap_or_default();
        let second = (seconds + offset_now).rem_euclid(i64::from(DAY));
        let Within { on, change_in } = within(from, to, u32::try_from(second).unwrap_or_default());
        let shift = |ahead: i64| offset(seconds + ahead).map_or(0, |then| then - offset_now);
        let until_ns = change_in.map(|change| {
            let wait = wait(change, shift).max(1);
            // The second began some part of a second ago.
            let begun = u64::try_from(nanos.rem_euclid(second_ns)).unwrap_or_default();
            now_ns + (wait * SECOND_NS).saturating_sub(begun).max(1)
        });
        Shows { now: on, until_ns }
    }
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

    /// The clock in `zone`, a POSIX rule.
    fn clock(zone: &str) -> WallClock {
        WallClock { zone: TimeZone::posix(zone).unwrap() }
    }

    fn moment(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    const BERLIN: &str = "CET-1CEST,M3.5.0,M10.5.0/3";

    #[test]
    fn the_next_time_is_a_deadline_on_the_monotonic_clock() {
        let at = |zone, hours, now| clock(zone).shows_at(hours, moment(now), 1_000);
        let shown = at("UTC0", (0, 1), "2026-06-01T00:00:30.25Z");
        assert_eq!(shown, Shows { now: true, until_ns: Some(1_000 + 29_750_000_000) });
        assert_eq!(at("UTC0", (60, 60), "2026-06-01T01:00:00Z").until_ns, None);
        // The clock is set to before 1970.
        let shown = at("UTC0", (0, 1), "1969-12-31T23:59:59.5Z");
        assert_eq!(shown, Shows { now: false, until_ns: Some(1_000 + 500_000_000) });
        let shown = WallClock::default().shows((0, 1), 1_000);
        assert!(shown.until_ns.is_some_and(|until| until <= 1_000 + u64::from(DAY) * SECOND_NS));
    }

    #[test]
    fn the_hours_are_those_of_the_time_zone_and_of_its_summer() {
        let hours = (LIGHT_FROM, DARK_FROM);
        let at = |zone, now| clock(zone).shows_at(hours, moment(now), 0);
        let hour = |hours: u64| Some(hours * 3600 * SECOND_NS);
        // 06:00 in London is 07:00 in Berlin in the winter, and 08:00 in
        // the summer.
        assert_eq!(at("UTC0", "2026-01-10T06:00:00Z"), Shows { now: false, until_ns: hour(1) });
        assert_eq!(at(BERLIN, "2026-01-10T06:00:00Z"), Shows { now: true, until_ns: hour(12) });
        assert_eq!(at(BERLIN, "2026-07-10T06:00:00Z"), Shows { now: true, until_ns: hour(11) });
        // The night in which summer begins is an hour shorter.
        assert_eq!(at(BERLIN, "2026-03-28T18:00:00Z"), Shows { now: false, until_ns: hour(11) });
        assert_eq!(at(BERLIN, "2026-10-24T17:00:00Z"), Shows { now: false, until_ns: hour(13) });
    }

    #[test]
    fn the_clock_is_that_of_the_zone_the_link_leads_to_when_it_is_read() {
        let folder = std::env::temp_dir().join(format!("wall-clock-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let link = folder.join("localtime");
        assert_eq!(WallClock::of(&link), WallClock::default(), "without a zone it is UTC's");
        std::fs::write(folder.join("east"), tzif(6 * 3600)).unwrap();
        std::fs::write(folder.join("none"), "no time zone").unwrap();
        let shown = |link: &Path| {
            WallClock::of(link).shows_at((LIGHT_FROM, DARK_FROM), moment("2026-01-10T02:00:00Z"), 0)
        };
        assert!(!shown(&link).now);
        std::os::unix::fs::symlink("east", &link).unwrap();
        assert!(shown(&link).now, "it is eight in the morning there");
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink("none", &link).unwrap();
        assert_eq!(WallClock::of(&link), WallClock::default());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// The file of a zone that is always `offset` seconds before UTC (RFC
    /// 9636): the empty first part of a version 2 file, and a second with
    /// one kind of time and no change.
    fn tzif(offset: i32) -> Vec<u8> {
        let header = |kinds: u32, letters: u32| {
            let mut header = b"TZif2".to_vec();
            header.extend([0; 15]);
            [0, 0, 0, 0, kinds, letters].iter().for_each(|n: &u32| header.extend(n.to_be_bytes()));
            header
        };
        let kind = |offset: i32| [&offset.to_be_bytes()[..], &[0, 0], b"EST\0"].concat();
        [header(1, 4), kind(offset), header(1, 4), kind(offset), b"\n<+06>-6\n".to_vec()].concat()
    }

    #[test]
    fn a_time_is_two_digits_a_colon_and_two_digits_of_the_24_hour_clock() {
        assert_eq!(minute_of_day("00:00"), Some(0));
        assert_eq!(minute_of_day("23:59"), Some(1439));
        assert_eq!((minute_of_day("07:00"), minute_of_day("19:00")), (Some(420), Some(1140)));
        for wrong in ["", "9:00", "09:0", "24:00", "12:60", "12-30", "+1:00", "12:30:00", " 1:00"] {
            assert_eq!(minute_of_day(wrong), None, "{wrong:?}");
        }
    }
}
