// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a notification with a time of its own is due, and due again (ADR
//! 1205).
//!
//! A local time is one of the computer's zone, whatever that is when it
//! comes. One that the clocks skip is the first after it, and one they
//! repeat comes once, as a service's timer does
//! ([`moment`]). An instant is the same everywhere, and repeats by the
//! calendar of UTC.

use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use notifications::{Notification, Repeat, When};
use serde::{Deserialize, Serialize};

use super::senders::Owner;
use crate::timerd::next::moment;

/// A day, in seconds: how late one that waits for its reader still shows.
pub const DAY: i64 = 24 * 60 * 60;

/// The longest a local time is written, with room for the parts of a second.
const LOCAL_MAX: usize = 32;

/// A notification that waits for its time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timed {
    /// It as it will show, with its number.
    pub note: Notification,
    /// Who sent it.
    pub owner: Owner,
    /// When it shows first.
    pub at: When,
    /// How often it shows again.
    pub repeat: Option<Repeat>,
    /// Its times up to this one are done with, in seconds since 1970.
    pub done: i64,
}

/// The ones that came due.
#[derive(Debug, Default, PartialEq)]
pub struct Due {
    /// Those to show, each with the time it was due at, the earliest first.
    pub shown: Vec<(i64, Timed)>,
    /// The numbers of those that were due more than a day ago, which are
    /// not shown.
    pub missed: Vec<u64>,
}

impl Timed {
    /// When it is due next in the computer's zone `zone`.
    pub fn due(&self, zone: &TimeZone) -> Option<i64> {
        next(&self.at, self.repeat.as_ref(), self.done, zone)
    }
}

/// Takes those of `timed` that are due at `now` out of it. One that repeats
/// stays, and is due once however many of its times passed: the latest.
pub fn take_due(timed: &mut Vec<Timed>, now: i64, zone: &TimeZone) -> Due {
    let mut due = Due::default();
    timed.retain_mut(|one| {
        if let Some(at) = latest(&one.at, one.repeat.as_ref(), one.done, now, zone) {
            one.done = now;
            if now - at < DAY {
                due.shown.push((at, one.clone()));
            } else {
                due.missed.push(one.note.id);
            }
        }
        one.due(zone).is_some()
    });
    due.shown.sort_by_key(|(at, _)| *at);
    due
}

/// `repeat` with each day of the week once: a sender may name one as often
/// as a line is long, and it is kept as it is.
pub fn of_each_day_once(repeat: &Repeat) -> Repeat {
    let mut repeat = repeat.clone();
    if let Repeat::Weekly(days) = &mut repeat {
        days.sort_unstable();
        days.dedup();
    }
    repeat
}

/// The moment before which the times of a notification sent at `now` are
/// done with; why it is refused, when it would never show.
///
/// # Errors
///
/// When `at` is no time, or one that is past by more than a day.
pub fn begin(at: &When, repeat: Option<&Repeat>, now: i64, zone: &TimeZone) -> Result<i64, String> {
    let short = !matches!(at, When::Local(text) if text.len() > LOCAL_MAX);
    let first = next(at, None, i64::MIN, zone)
        .filter(|_| short)
        .ok_or("its time is no date and time, such as 2026-12-24T08:00")?;
    // One that repeats is not late for a time before it was sent.
    let done = if repeat.is_some() && first <= now { now } else { now - DAY };
    match next(at, repeat, done, zone) {
        Some(_) => Ok(done),
        None => Err("its time is past".into()),
    }
}

/// The first time after `after` of what shows at `at` and then as `repeat`
/// says.
fn next(at: &When, repeat: Option<&Repeat>, after: i64, zone: &TimeZone) -> Option<i64> {
    let (first, zone) = match at {
        When::Instant(at) => {
            (Timestamp::from_second(*at).ok()?.to_zoned(TimeZone::UTC).datetime(), &TimeZone::UTC)
        }
        When::Local(text) => (text.parse::<DateTime>().ok()?, zone),
    };
    let begins = moment(first, zone)?;
    if begins > after {
        return Some(begins);
    }
    let repeat = repeat?;
    if let Repeat::Every(seconds) = repeat {
        let passed = (after - begins) / i64::from(*seconds) + 1;
        return begins.checked_add(passed.checked_mul(i64::from(*seconds))?);
    }
    let today = zone.to_datetime(Timestamp::from_second(after).ok()?).date();
    days(repeat, first.date(), today)
        .into_iter()
        .filter(|day| *day > first.date())
        .filter_map(|day| moment(day.to_datetime(first.time()), zone))
        .find(|&time| time > after)
}

/// The latest time after `after` that came by `now`.
fn latest(
    at: &When,
    repeat: Option<&Repeat>,
    after: i64,
    now: i64,
    zone: &TimeZone,
) -> Option<i64> {
    // Two times are never further apart, so the search begins close to now
    // however long ago `after` is.
    let apart = match repeat {
        None => i64::MAX,
        Some(Repeat::Every(seconds)) => i64::from(*seconds),
        Some(Repeat::Daily) => 2 * DAY,
        Some(Repeat::Weekly(_)) => 8 * DAY,
        Some(Repeat::Monthly) => 32 * DAY,
        Some(Repeat::Yearly) => 367 * DAY,
    };
    let mut from = after.max(now.saturating_sub(apart).saturating_sub(1));
    let mut latest = None;
    while let Some(time) = next(at, repeat, from, zone).filter(|time| *time <= now) {
        latest = Some(time);
        from = time;
    }
    latest
}

/// The days around `today` and after it on which what began on `first`
/// shows again, in order, as many as hold the next one.
fn days(repeat: &Repeat, first: Date, today: Date) -> Vec<Date> {
    let every_day = |count: usize| {
        std::iter::successors(today.yesterday().ok(), |day| day.tomorrow().ok()).take(count)
    };
    // The first's day of the month, or a shorter month's last.
    let in_month = |year: i16, month: i8| {
        let begins = Date::new(year, month, 1).ok()?;
        Date::new(year, month, first.day().min(begins.days_in_month())).ok()
    };
    match repeat {
        Repeat::Daily => every_day(4).collect(),
        Repeat::Weekly(days) => every_day(10)
            .filter(|day| days.contains(&day.weekday().to_monday_one_offset().unsigned_abs()))
            .collect(),
        Repeat::Monthly => {
            let month = i32::from(today.year()) * 12 + i32::from(today.month()) - 1;
            (month - 1..month + 3)
                .filter_map(|month| {
                    let year = i16::try_from(month.div_euclid(12)).ok()?;
                    in_month(year, i8::try_from(month.rem_euclid(12) + 1).ok()?)
                })
                .collect()
        }
        Repeat::Yearly => (today.year().saturating_sub(1)..=today.year().saturating_add(1))
            .filter_map(|year| in_month(year, first.month()))
            .collect(),
        Repeat::Every(_) => Vec::new(),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Seconds since 1970 of `text`, a date and time in UTC.
    pub fn utc(text: &str) -> i64 {
        let local: DateTime = text.parse().unwrap();
        local.to_zoned(TimeZone::UTC).unwrap().timestamp().as_second()
    }

    /// Central Europe's time by its rule, which needs no tzdata file: the
    /// clocks skip 2:00 to 3:00 on March 28, 2027, and repeat it on October
    /// 31.
    pub fn berlin() -> TimeZone {
        TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap()
    }

    fn local(text: &str) -> When {
        When::Local(text.into())
    }

    /// The first `count` times of what is sent before any of them.
    fn times(at: &When, repeat: &Repeat, count: usize) -> Vec<i64> {
        let mut after = i64::MIN;
        let mut times = Vec::new();
        for _ in 0..count {
            after = next(at, Some(repeat), after, &berlin()).unwrap();
            times.push(after);
        }
        times
    }

    fn timed(at: When, repeat: Option<Repeat>, done: i64) -> Timed {
        let owner = Owner::default();
        Timed { note: Notification::default(), owner, at, repeat, done }
    }

    #[test]
    fn a_local_time_is_the_computer_s_and_an_instant_is_the_same_everywhere() {
        let at = local("2026-12-24T08:00");
        assert_eq!(next(&at, None, 0, &berlin()), Some(utc("2026-12-24T07:00")));
        assert_eq!(next(&at, None, 0, &TimeZone::UTC), Some(utc("2026-12-24T08:00")));
        let at = When::Instant(utc("2026-12-24T08:00"));
        assert_eq!(next(&at, None, 0, &berlin()), Some(utc("2026-12-24T08:00")));
    }

    #[test]
    fn a_time_the_clocks_skip_is_the_first_after_it_and_one_they_repeat_comes_once() {
        let skipped = times(&local("2027-03-27T02:30"), &Repeat::Daily, 3);
        let expected = ["2027-03-27T01:30", "2027-03-28T01:00", "2027-03-29T00:30"];
        assert_eq!(skipped, expected.map(utc));
        let repeated = times(&local("2027-10-30T02:30"), &Repeat::Daily, 3);
        let expected = ["2027-10-30T00:30", "2027-10-31T00:30", "2027-11-01T01:30"];
        assert_eq!(repeated, expected.map(utc));
    }

    #[test]
    fn a_week_a_month_and_a_year_repeat_on_the_days_they_have() {
        // It shows first when it was asked to, a Thursday, and then on the
        // days named.
        let weekly = times(&local("2026-12-24T08:00"), &Repeat::Weekly(vec![1, 5]), 4);
        let days = ["2026-12-24", "2026-12-25", "2026-12-28", "2027-01-01"];
        assert_eq!(weekly, days.map(|day| utc(&format!("{day}T07:00"))));
        let monthly = times(&local("2027-01-31T12:00"), &Repeat::Monthly, 4);
        let days = ["2027-01-31T11", "2027-02-28T11", "2027-03-31T10", "2027-04-30T10"];
        assert_eq!(monthly, days.map(|hour| utc(&format!("{hour}:00"))));
        let yearly = times(&local("2028-02-29T12:00"), &Repeat::Yearly, 5);
        let days = ["2028-02-29", "2029-02-28", "2030-02-28", "2031-02-28", "2032-02-29"];
        assert_eq!(yearly, days.map(|day| utc(&format!("{day}T11:00"))));
        let every = times(&When::Instant(1000), &Repeat::Every(90), 3);
        assert_eq!(every, [1000, 1090, 1180]);
    }

    #[test]
    fn one_whose_time_is_past_or_none_is_refused() {
        let now = utc("2026-12-24T08:00");
        let long = format!("2026-12-24T09:00[u-ca={}]", "x".repeat(30_000));
        for wrong in ["tomorrow", "2026-12-32T08:00", "", "2026-12-20T08:00", &long] {
            assert!(begin(&local(wrong), None, now, &berlin()).is_err(), "{wrong:?}");
        }
        // One of an hour ago shows at once, and one that repeats at its next
        // time.
        assert_eq!(begin(&When::Instant(now - 3600), None, now, &berlin()), Ok(now - DAY));
        let daily = When::Instant(now - 3600);
        assert_eq!(begin(&daily, Some(&Repeat::Daily), now, &berlin()), Ok(now));
        assert!(begin(&When::Instant(i64::MAX), None, now, &berlin()).is_err());
    }

    #[test]
    fn a_day_of_the_week_that_is_named_often_is_kept_once() {
        let days = [5, 1].repeat(8000);
        assert_eq!(of_each_day_once(&Repeat::Weekly(days)), Repeat::Weekly(vec![1, 5]));
        assert_eq!(of_each_day_once(&Repeat::Daily), Repeat::Daily);
    }

    #[test]
    fn one_less_than_a_day_late_shows_and_a_later_one_is_missed() {
        let now = utc("2026-12-24T08:00");
        let mut waiting = vec![
            timed(When::Instant(now - DAY + 1), None, 0),
            timed(When::Instant(now - DAY), None, 0),
            timed(When::Instant(now + 1), None, 0),
        ];
        let due = take_due(&mut waiting, now, &berlin());
        assert_eq!((due.shown.len(), due.missed.len()), (1, 1));
        assert_eq!(due.shown[0].0, now - DAY + 1);
        assert_eq!(waiting.len(), 1);
        assert_eq!(take_due(&mut waiting, now, &berlin()), Due::default());
    }

    #[test]
    fn one_that_repeats_keeps_only_the_latest_time_that_passed() {
        let now = utc("2026-12-24T08:00");
        let sent = now - 400 * DAY;
        let mut waiting = vec![
            timed(When::Instant(sent + 3600), Some(Repeat::Daily), sent),
            timed(When::Instant(sent), Some(Repeat::Every(60)), sent),
            timed(When::Instant(now - 40 * DAY), Some(Repeat::Monthly), sent),
        ];
        let due = take_due(&mut waiting, now, &TimeZone::UTC);
        assert_eq!(
            due.shown.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
            [now - DAY + 3600, now]
        );
        assert_eq!(due.missed.len(), 1);
        let next: Vec<_> = waiting.iter().map(|one| one.due(&TimeZone::UTC).unwrap()).collect();
        assert_eq!(next[..2], [now + 3600, now + 60]);
        assert!(take_due(&mut waiting, now, &TimeZone::UTC).shown.is_empty());
    }
}
