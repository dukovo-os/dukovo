// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A day, and the day of the week.

use std::fmt;
use std::str::FromStr;

use jiff::Span;
use jiff::civil;

use super::settings::time_settings;
use super::{DateTime, ParseError, Time, TimeZone};

/// Names a day of the week. The week it makes starts on Monday, as ISO 8601's
/// does; a person's own first day is [`TimeSettings::first_day`].
///
/// [`TimeSettings::first_day`]: super::TimeSettings::first_day
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Weekday {
    /// Monday.
    Monday,
    /// Tuesday.
    Tuesday,
    /// Wednesday.
    Wednesday,
    /// Thursday.
    Thursday,
    /// Friday.
    Friday,
    /// Saturday.
    Saturday,
    /// Sunday.
    Sunday,
}

impl Weekday {
    const ALL: [Weekday; 7] = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ];

    /// Its English name, which `Display` writes and `FromStr` reads.
    fn name(self) -> &'static str {
        match self {
            Weekday::Monday => "Monday",
            Weekday::Tuesday => "Tuesday",
            Weekday::Wednesday => "Wednesday",
            Weekday::Thursday => "Thursday",
            Weekday::Friday => "Friday",
            Weekday::Saturday => "Saturday",
            Weekday::Sunday => "Sunday",
        }
    }

    /// How many days after Monday it is, from 0 to 6.
    #[must_use]
    pub fn days_from_monday(self) -> u8 {
        self.as_jiff().to_monday_zero_offset().cast_unsigned()
    }

    fn as_jiff(self) -> civil::Weekday {
        match self {
            Weekday::Monday => civil::Weekday::Monday,
            Weekday::Tuesday => civil::Weekday::Tuesday,
            Weekday::Wednesday => civil::Weekday::Wednesday,
            Weekday::Thursday => civil::Weekday::Thursday,
            Weekday::Friday => civil::Weekday::Friday,
            Weekday::Saturday => civil::Weekday::Saturday,
            Weekday::Sunday => civil::Weekday::Sunday,
        }
    }

    fn from_jiff(weekday: civil::Weekday) -> Weekday {
        Weekday::ALL[usize::from(weekday.to_monday_zero_offset().cast_unsigned())]
    }
}

impl fmt::Display for Weekday {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Weekday {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Weekday, ParseError> {
        Weekday::ALL
            .into_iter()
            .find(|weekday| weekday.name().eq_ignore_ascii_case(text))
            .ok_or_else(|| ParseError::new("a day of the week (Monday)", text))
    }
}

as_text!(Weekday, "the English name of a day of the week");

/// Holds a day of the ISO calendar, from the year -9999 to 9999: what a calendar
/// on a wall shows, with no zone. `Date::new(2026, 12, 9)` makes one, and
/// it prints and reads as `2026-12-09`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date(civil::Date);

impl Date {
    /// The day `year`, `month` (1 to 12) and `day` name, or `None` for a
    /// day that does not exist, such as February 30.
    #[must_use]
    pub fn new(year: i32, month: u8, day: u8) -> Option<Date> {
        let year = i16::try_from(year).ok()?;
        let month = i8::try_from(month).ok()?;
        let day = i8::try_from(day).ok()?;
        civil::Date::new(year, month, day).ok().map(Date)
    }

    pub(crate) fn from_jiff(date: civil::Date) -> Date {
        Date(date)
    }

    pub(crate) fn to_jiff(self) -> civil::Date {
        self.0
    }

    /// The year, in the ISO calendar.
    #[must_use]
    pub fn year(self) -> i32 {
        i32::from(self.0.year())
    }

    /// The month, from 1 for January to 12.
    #[must_use]
    pub fn month(self) -> u8 {
        self.0.month().cast_unsigned()
    }

    /// The day of the month, from 1.
    #[must_use]
    pub fn day(self) -> u8 {
        self.0.day().cast_unsigned()
    }

    /// The day of the week.
    #[must_use]
    pub fn weekday(self) -> Weekday {
        Weekday::from_jiff(self.0.weekday())
    }

    /// The first day of this day's month.
    #[must_use]
    pub fn first_of_month(self) -> Date {
        Date(self.0.first_of_month())
    }

    /// How many days this day's month has, from 28 to 31.
    #[must_use]
    pub fn days_in_month(self) -> u8 {
        self.0.days_in_month().cast_unsigned()
    }

    /// The day `days` after this one, or before it when `days` is
    /// negative; the last or the first day there is when that is out of
    /// reach.
    #[must_use]
    pub fn plus_days(self, days: i64) -> Date {
        self.moved(Span::new().try_days(days), days < 0)
    }

    /// The same day of the month `months` later, or earlier when `months`
    /// is negative, and the last day of that month when it has no such
    /// day: January 31 plus one month is February 28 or 29.
    #[must_use]
    pub fn plus_months(self, months: i32) -> Date {
        self.moved(Span::new().try_months(months), months < 0)
    }

    /// Adds `span` to this day, stopping at the first or the last day of
    /// the calendar when it reaches past it.
    fn moved(self, span: Result<Span, jiff::Error>, backwards: bool) -> Date {
        match span.and_then(|span| self.0.checked_add(span)) {
            Ok(date) => Date(date),
            Err(_) if backwards => Date(civil::Date::MIN),
            Err(_) => Date(civil::Date::MAX),
        }
    }

    /// The first day of the week this day is in, when weeks start on
    /// `first`.
    #[must_use]
    pub fn start_of_week(self, first: Weekday) -> Date {
        let since_first = (self.weekday().days_from_monday() + 7 - first.days_from_monday()) % 7;
        self.plus_days(-i64::from(since_first))
    }

    /// How many days it is from this day to `other`: negative when `other`
    /// is earlier.
    #[must_use]
    pub fn days_until(self, other: Date) -> i64 {
        other.day_number() - self.day_number()
    }

    /// The days from 1970-01-01 to this one in the Gregorian calendar,
    /// by the civil-days algorithm: the year starts in March, so a leap day
    /// is the last day of its year.
    pub(crate) fn day_number(self) -> i64 {
        let (year, month, day) =
            (i64::from(self.year()), i64::from(self.month()), i64::from(self.day()));
        let year = if month <= 2 { year - 1 } else { year };
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }

    /// The day this many days after 1970-01-01, or before it, if the
    /// calendar has it.
    pub(crate) fn of_day_number(days: i64) -> Option<Date> {
        const FIRST: civil::Date = civil::date(1970, 1, 1);
        let span = Span::new().try_days(days).ok()?;
        FIRST.checked_add(span).ok().map(Date)
    }

    /// The instant the person's clock shows `time` on this day. A time the
    /// clocks skip, as 2:30 on the night they go forward, is moved on by
    /// the gap, to 3:30; a time they repeat is taken at its first
    /// showing. The person's zone is read as a system value is, so a view
    /// that calls this is built again when the zone changes.
    #[must_use]
    pub fn at(self, time: Time) -> DateTime {
        self.at_in(time, time_settings().zone())
    }

    /// The same in `zone`.
    #[must_use]
    pub fn at_in(self, time: Time, zone: TimeZone) -> DateTime {
        DateTime::on_wall(self, time, zone)
    }
}

impl fmt::Debug for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Date({})", self.0)
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl FromStr for Date {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Date, ParseError> {
        // A date and a time together name an instant, which is no day.
        let parsed = if text.contains(['T', 't', ' ']) { None } else { text.parse().ok() };
        parsed.map(Date).ok_or_else(|| ParseError::new("a date (2026-12-09)", text))
    }
}

as_text!(
    Date,
    "a date as ISO 8601 writes it (2026-12-09)",
    "date",
    |date: Date| i128::from(date.day_number()),
    |days| Date::of_day_number(i64::try_from(days).ok()?)
);
