// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The steps that a person counts time in, for the ticks of a chart's axis
//! and of a ruler of time: seconds, quarters of an hour, days, weeks from
//! the person's first day, months and years.
//!
//! Steps stand on the wall's clock and calendar: 3 o'clock is 3 o'clock on
//! the day that the clocks change, however long after midnight it comes.
//! Which of them show stays the same as the view moves along, since they are
//! counted from fixed days and not from what is in view.

use std::time::Duration;

use super::{Date, DateTime, Time, TimeZone, Weekday};
use crate::{Text, format, system};

pub(crate) const MINUTE: u32 = 60;
pub(crate) const HOUR: u32 = 60 * MINUTE;
pub(crate) const DAY: u32 = 24 * HOUR;

/// The most moments that are given at once: more than any screen has room
/// for.
const MOST: usize = 1_000;

/// The person's clock and calendar, as steps need them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wall {
    pub(crate) zone: TimeZone,
    pub(crate) first_day: Weekday,
}

impl Wall {
    /// As the person set them.
    pub(crate) fn of_person() -> Wall {
        let settings = system::time_settings();
        Wall { zone: settings.zone(), first_day: settings.first_day() }
    }

    /// When `date` begins, in seconds since 1970.
    pub(crate) fn begins(self, date: Date) -> f64 {
        seconds(date.at_in(Time::MIDNIGHT, self.zone))
    }

    /// The day that `moment`, in seconds since 1970, is on; none for one
    /// that no calendar reaches.
    pub(crate) fn date(self, moment: f64) -> Option<Date> {
        Some(moment_at(moment)?.date_in(self.zone))
    }
}

/// `moment` in seconds since 1970, with what is less than one.
pub(crate) fn seconds(moment: DateTime) -> f64 {
    moment.nanoseconds() as f64 / 1e9
}

/// The moment `seconds` after 1970 began, or before it; none for what is no
/// such number.
pub(crate) fn moment_at(seconds: f64) -> Option<DateTime> {
    let away = Duration::try_from_secs_f64(seconds.abs()).ok()?;
    let epoch = DateTime::UNIX_EPOCH;
    Some(if seconds < 0.0 { epoch.minus(away) } else { epoch.plus(away) })
}

/// A step from one tick to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimeStep {
    /// So many seconds of the clock, which go into a day without a rest.
    Clock(u32),
    /// So many days.
    Days(u32),
    /// So many weeks, from the person's first day.
    Weeks(u32),
    /// So many months, from the first of a year.
    Months(u32),
}

use TimeStep::{Clock, Days, Months, Weeks};

/// Each step up to a year with the one that goes into it, for a ruler's
/// small ticks.
const STEPS: [(TimeStep, TimeStep); 24] = [
    (Clock(1), Clock(1)),
    (Clock(5), Clock(1)),
    (Clock(10), Clock(2)),
    (Clock(15), Clock(5)),
    (Clock(30), Clock(5)),
    (Clock(MINUTE), Clock(10)),
    (Clock(2 * MINUTE), Clock(30)),
    (Clock(5 * MINUTE), Clock(MINUTE)),
    (Clock(10 * MINUTE), Clock(2 * MINUTE)),
    (Clock(15 * MINUTE), Clock(5 * MINUTE)),
    (Clock(30 * MINUTE), Clock(5 * MINUTE)),
    (Clock(HOUR), Clock(10 * MINUTE)),
    (Clock(2 * HOUR), Clock(30 * MINUTE)),
    (Clock(3 * HOUR), Clock(30 * MINUTE)),
    (Clock(6 * HOUR), Clock(HOUR)),
    (Clock(12 * HOUR), Clock(2 * HOUR)),
    (Days(1), Clock(6 * HOUR)),
    (Days(2), Clock(12 * HOUR)),
    (Weeks(1), Days(1)),
    (Weeks(2), Days(1)),
    (Months(1), Weeks(1)),
    (Months(3), Months(1)),
    (Months(6), Months(1)),
    (Months(12), Months(3)),
];

impl TimeStep {
    /// The least step that is no shorter than `least` seconds, and the small
    /// one that goes into it.
    pub(crate) fn at_least(least: f64) -> (TimeStep, TimeStep) {
        if let Some(found) = STEPS.iter().find(|(step, _)| step.length() >= least) {
            return *found;
        }
        // The calendar has 10,000 years.
        let years = [1, 10, 100, 1_000].map(|power| [2, 5, 10].map(|times| times * power));
        let long_enough = |years: &&u32| Months(12 * **years).length() >= least;
        let years = years.as_flattened().iter().find(long_enough).map_or(10_000, |years| *years);
        let small = if years % 5 == 0 { years / 5 } else { years / 2 };
        (Months(12 * years), Months(12 * small))
    }

    /// About how long it is, in seconds: at its longest.
    pub(crate) fn length(self) -> f64 {
        match self {
            Clock(seconds) => f64::from(seconds),
            Days(days) => f64::from(days) * f64::from(DAY),
            Weeks(weeks) => f64::from(weeks) * 7.0 * f64::from(DAY),
            Months(months) => f64::from(months) * 31.0 * f64::from(DAY),
        }
    }

    /// `times` steps on from `moment`, or back when it is negative: a day on
    /// is the same time of the next day, however long that day is. `moment`
    /// itself when no calendar reaches it.
    pub(crate) fn go(self, moment: f64, times: i32, wall: Wall) -> f64 {
        let on_wall = |to: &dyn Fn(Date) -> Date| {
            let Some(from) = moment_at(moment) else { return moment };
            let (date, time) = (from.date_in(wall.zone), from.time_in(wall.zone));
            seconds(to(date).at_in(time, wall.zone))
        };
        match self {
            Clock(by) => moment + f64::from(by) * f64::from(times),
            Days(days) => on_wall(&|date| date.plus_days(i64::from(times) * i64::from(days))),
            Weeks(weeks) => {
                on_wall(&|date| date.plus_days(i64::from(times) * 7 * i64::from(weeks)))
            }
            // The calendar's 120,000 months fit in an i32.
            Months(months) => {
                on_wall(&|date| date.plus_months(times.saturating_mul(months as i32)))
            }
        }
    }

    /// How a tick of it on `date` reads: by the unit it steps by.
    pub(crate) fn name_of_day(self, date: Date) -> Text {
        match self {
            Clock(_) | Days(_) | Weeks(_) => format::month_day(date),
            Months(months) if months < 12 && date.month() > 1 => format::month(date),
            Months(_) => Text::message("dukui-chart-year").arg("year", date.year()),
        }
    }

    /// How a tick of it at `moment` reads: midnight as the day it begins,
    /// and other times without the seconds where all of them would be zero.
    pub(crate) fn name(self, moment: DateTime, wall: Wall) -> Text {
        let (date, time) = (moment.date_in(wall.zone), moment.time_in(wall.zone));
        match self {
            Clock(_) if time == Time::MIDNIGHT => format::month_day(date),
            Clock(by) if by % MINUTE != 0 => format::time_with_seconds(time),
            Clock(_) => format::time(time),
            _ => self.name_of_day(date),
        }
    }

    /// The days it steps to, from the one at `first` or the last before it.
    /// A step of the clock steps from day to day.
    pub(crate) fn dates(self, first: Date, wall: Wall) -> impl Iterator<Item = Date> {
        let (start, days, months) = match self {
            Clock(_) => (first, 1, 0),
            Days(days) => {
                let into = first.day_number().rem_euclid(i64::from(days));
                (first.plus_days(-into), i64::from(days), 0)
            }
            Weeks(weeks) => {
                let week = first.start_of_week(wall.first_day);
                // The weeks since 1970 say which of several a step begins at.
                let into = week.day_number().div_euclid(7).rem_euclid(i64::from(weeks));
                (week.plus_days(-7 * into), 7 * i64::from(weeks), 0)
            }
            Months(months) => {
                let since = first.year() * 12 + i32::from(first.month()) - 1;
                // The calendar's 120,000 months fit in an i32.
                let into = since.rem_euclid(months as i32);
                (first.first_of_month().plus_months(-into), 0, months as i32)
            }
        };
        (0..MOST as i32).map(move |index| {
            if months > 0 {
                start.plus_months(index * months)
            } else {
                start.plus_days(i64::from(index) * days)
            }
        })
    }

    /// The moments it steps to from `from` to `to`, both among them, in
    /// seconds since 1970.
    pub(crate) fn moments(self, from: f64, to: f64, wall: Wall) -> Vec<f64> {
        let Some(first) = wall.date(from) else { return Vec::new() };
        let begins = |date: Date| wall.begins(date);
        let mut at: Vec<f64> = match self {
            Clock(by) if by <= HOUR => {
                let by = f64::from(by);
                // Zones are whole quarters of an hour from UTC, but not
                // whole hours.
                let shift = begins(first).rem_euclid(by);
                let start = ((from - shift) / by).ceil();
                let at = (0..MOST).map(|index| (start + index as f64) * by + shift);
                at.take_while(|moment| *moment <= to).collect()
            }
            Clock(by) => {
                let hours = (0..24).step_by((by / HOUR) as usize);
                let days = self.dates(first, wall).take_while(|date| begins(*date) <= to);
                days.flat_map(|date| {
                    hours
                        .clone()
                        .map(move |hour| seconds(date.at_in(Time::new(hour, 0), wall.zone)))
                })
                .take(MOST)
                .collect()
            }
            _ => self.dates(first, wall).map(begins).take_while(|at| *at <= to).collect(),
        };
        at.retain(|moment| (from..=to).contains(moment));
        // The first and the last day of the calendar are met many times.
        at.dedup();
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_york() -> Wall {
        let zone = TimeZone::named("America/New_York").expect("a zone of the test's");
        Wall { zone, first_day: Weekday::Monday }
    }

    fn date(year: i32, month: u8, day: u8) -> Date {
        Date::new(year, month, day).expect("a day")
    }

    #[test]
    fn a_step_is_the_least_that_is_long_enough() {
        for (least, step) in [
            (0.0, Clock(1)),
            (11.0 * 60.0, Clock(15 * MINUTE)),
            (4.0 * 3600.0, Clock(6 * HOUR)),
            (86_401.0, Days(2)),
            (20.0 * 86_400.0, Months(1)),
            (366.0 * 86_400.0, Months(12)),
            (3.0 * 366.0 * 86_400.0, Months(60)),
            (11.0 * 366.0 * 86_400.0, Months(240)),
            (1e30, Months(120_000)),
        ] {
            assert_eq!(TimeStep::at_least(least).0, step, "{least}");
        }
    }

    #[test]
    fn a_small_step_goes_into_the_one_it_is_for() {
        for (step, small) in STEPS {
            match (step, small) {
                (Months(_), Weeks(_)) => {}
                (Months(step), Months(small)) => assert_eq!(step % small, 0),
                _ => assert_eq!(step.length() % small.length(), 0.0, "{step:?}"),
            }
        }
        for years in [2.0, 4.0, 9.0, 15.0, 40.0] {
            let (Months(step), Months(small)) = TimeStep::at_least(years * 366.0 * 86_400.0) else {
                panic!("{years} years step by months");
            };
            assert_eq!((step % small, small % 12), (0, 0), "{years}");
        }
    }

    #[test]
    fn the_hours_of_a_day_that_the_clocks_change_on_are_those_of_the_clock() {
        let wall = new_york();
        // The clocks go forward on March 8 and back on November 1.
        for day in [date(2026, 3, 8), date(2026, 11, 1)] {
            let (from, to) = (wall.begins(day), wall.begins(day.plus_days(2)));
            let at = Clock(6 * HOUR).moments(from, to, wall);
            let hours: Vec<u8> = at
                .iter()
                .map(|at| moment_at(*at).expect("a moment").time_in(wall.zone).hour())
                .collect();
            assert_eq!(hours, [0, 6, 12, 18, 0, 6, 12, 18, 0], "{day:?}");
        }
    }

    #[test]
    fn a_step_shows_the_same_days_wherever_the_view_begins() {
        let wall = new_york();
        for step in [Days(2), Weeks(1), Weeks(2), Months(3), Months(24)] {
            let all: Vec<Date> = step.dates(date(2026, 1, 3), wall).take(4).collect();
            let later: Vec<Date> = step.dates(all[1].plus_days(1), wall).take(3).collect();
            assert_eq!(later, all[1..], "{step:?}");
        }
        assert_eq!(Weeks(1).dates(date(2026, 1, 3), wall).next(), Some(date(2025, 12, 29)));
        assert_eq!(Months(24).dates(date(2027, 5, 3), wall).next(), Some(date(2026, 1, 1)));
    }

    #[test]
    fn a_day_on_is_the_same_time_of_the_next_day() {
        let wall = new_york();
        let time = Time::new(9, 30);
        let at = |date: Date| seconds(date.at_in(time, wall.zone));
        let day = date(2026, 3, 7);
        assert_eq!(Days(1).go(at(day), 1, wall), at(date(2026, 3, 8)), "a day of 23 hours");
        assert_eq!(Weeks(1).go(at(day), -1, wall), at(date(2026, 2, 28)));
        assert_eq!(Months(1).go(at(date(2026, 1, 31)), 1, wall), at(date(2026, 2, 28)));
        assert_eq!(Clock(60).go(100.0, 10, wall), 700.0);
    }

    #[test]
    fn a_tick_reads_by_the_unit_of_its_step() {
        let wall = new_york();
        let read = |step: TimeStep, date: Date, time: Time| {
            step.name(date.at_in(time, wall.zone), wall).in_english()
        };
        let noon = Time::new(12, 0);
        assert_eq!(read(Clock(HOUR), date(2026, 5, 4), Time::MIDNIGHT), "May 4");
        assert_eq!(
            read(Clock(HOUR), date(2026, 5, 4), noon),
            read(Clock(MINUTE), date(2026, 5, 4), noon)
        );
        assert_ne!(
            read(Clock(5), date(2026, 5, 4), noon),
            read(Clock(HOUR), date(2026, 5, 4), noon)
        );
        assert_eq!(read(Weeks(1), date(2026, 5, 4), Time::MIDNIGHT), "May 4");
        assert_ne!(
            read(Months(3), date(2026, 1, 1), Time::MIDNIGHT),
            read(Months(3), date(2026, 4, 1), Time::MIDNIGHT)
        );
    }

    #[test]
    fn the_ends_of_the_calendar_end_the_steps() {
        let wall = new_york();
        assert!(Months(120_000).moments(-1e12, 1e12, wall).len() <= MOST);
        assert_eq!(Days(1).moments(f64::NAN, 1.0, wall), Vec::<f64>::new());
        assert_eq!(Days(1).moments(1e300, 2e300, wall), Vec::<f64>::new());
    }
}
