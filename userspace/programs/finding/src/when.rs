// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The days a question asks for: `today`, `week`, `2026-12`, `>2026-12-20`,
//! `2026-01..2026-03`.

use std::fmt;

use serde::{Deserialize, Serialize};
use sysapi::time::{Civil, from_local, local};

/// When a file was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum When {
    /// Since midnight.
    Today,
    /// On the day before.
    Yesterday,
    /// Today or on the six days before.
    Week,
    /// Today or on the 29 days before.
    Month,
    /// Today or on the 364 days before.
    Year,
    /// From the start of the first to the end of the second.
    Between(Option<Date>, Option<Date>),
    /// After the end of it.
    After(Date),
    /// Before the start of it.
    Before(Date),
}

/// A day, a month without a day, or a year without either.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Date {
    year: u16,
    month: Option<u8>,
    day: Option<u8>,
}

/// The seconds of a span, from 1970: those at or after the first and before
/// the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span(pub i64, pub i64);

impl Span {
    /// Whether `second` is in it.
    #[must_use]
    pub fn holds(&self, second: i64) -> bool {
        (self.0..self.1).contains(&second)
    }
}

impl Date {
    /// The year, the month and the day, as far as it says them.
    #[must_use]
    pub fn parts(self) -> (u16, Option<u8>, Option<u8>) {
        (self.year, self.month, self.day)
    }

    fn read(typed: &str) -> Option<Date> {
        let mut parts = typed.split('-');
        let mut number = |digits: usize, among: std::ops::RangeInclusive<u16>| match parts.next() {
            None => Some(None),
            Some(part) => {
                let plain = part.len() == digits && part.bytes().all(|b| b.is_ascii_digit());
                let number = part.parse().ok().filter(|number| plain && among.contains(number))?;
                Some(Some(number))
            }
        };
        let year = number(4, 1970..=9999)??;
        let month = number(2, 1..=12)?.map(|month| month as u8);
        let last = month.map_or(31, |month| u16::from(days_of(year, month)));
        let day = number(2, 1..=last)?.map(|day| day as u8);
        parts.next().is_none().then_some(Date { year, month, day })
    }

    /// The first second of it, where the computer is.
    fn start(self) -> Option<i64> {
        midnight(i64::from(self.year), self.month.unwrap_or(1), u32::from(self.day.unwrap_or(1)))
    }

    /// The first second after it.
    fn end(self) -> Option<i64> {
        let year = i64::from(self.year);
        match (self.month, self.day) {
            (None, _) => midnight(year + 1, 1, 1),
            (Some(12), None) => midnight(year + 1, 1, 1),
            (Some(month), None) => midnight(year, month + 1, 1),
            (Some(month), Some(day)) => midnight(year, month, u32::from(day) + 1),
        }
    }
}

fn days_of(year: u16, month: u8) -> u8 {
    let leap = year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400);
    match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The first second of a day; `day` may be one past the last of the month.
fn midnight(year: i64, month: u8, day: u32) -> Option<i64> {
    let date = Civil { year, month: u32::from(month), day, ..Civil::default() };
    from_local(&date).ok().map(|(seconds, _)| seconds)
}

impl When {
    /// What `typed` says, in small letters; none if it says no days.
    #[must_use]
    pub fn read(typed: &str) -> Option<When> {
        Some(match typed {
            "today" => When::Today,
            "yesterday" => When::Yesterday,
            "week" => When::Week,
            "month" => When::Month,
            "year" => When::Year,
            _ => {
                if let Some((first, last)) = typed.split_once("..") {
                    let (first, last) = (Date::read(first)?, Date::read(last)?);
                    if first.start()? >= last.end()? {
                        return None;
                    }
                    When::Between(Some(first), Some(last))
                } else if let Some(first) = typed.strip_prefix(">=") {
                    When::Between(Some(Date::read(first)?), None)
                } else if let Some(last) = typed.strip_prefix("<=") {
                    When::Between(None, Some(Date::read(last)?))
                } else if let Some(date) = typed.strip_prefix('>') {
                    When::After(Date::read(date)?)
                } else if let Some(date) = typed.strip_prefix('<') {
                    When::Before(Date::read(date)?)
                } else {
                    let date = Date::read(typed)?;
                    When::Between(Some(date), Some(date))
                }
            }
        })
    }

    /// The seconds it is, at the moment `now`. All there are where the
    /// computer has no calendar for that.
    #[must_use]
    pub fn span(&self, now: i64) -> Span {
        let start = |days: i64| {
            // Noon is on the same day however the clocks were changed.
            let day =
                local(now).ok().map(|today| Civil { hour: 12, minute: 0, second: 0, ..today });
            let noon = day.and_then(|day| from_local(&day).ok()).map_or(now, |(noon, _)| noon);
            let then = local(noon - days * 86_400).ok();
            then.and_then(|then| midnight(then.year, then.month as u8, then.day))
        };
        let since = |days: i64| Span(start(days).unwrap_or(i64::MIN), i64::MAX);
        match self {
            When::Today => since(0),
            When::Yesterday => Span(since(1).0, start(0).unwrap_or(i64::MAX)),
            When::Week => since(6),
            When::Month => since(29),
            When::Year => since(364),
            When::Between(first, last) => Span(
                first.and_then(Date::start).unwrap_or(i64::MIN),
                last.and_then(Date::end).unwrap_or(i64::MAX),
            ),
            When::After(date) => Span(date.end().unwrap_or(i64::MIN), i64::MAX),
            When::Before(date) => Span(i64::MIN, date.start().unwrap_or(i64::MAX)),
        }
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}", self.year)?;
        for part in [self.month, self.day].into_iter().flatten() {
            write!(f, "-{part:02}")?;
        }
        Ok(())
    }
}

/// As it is typed.
impl fmt::Display for When {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            When::Today => f.write_str("today"),
            When::Yesterday => f.write_str("yesterday"),
            When::Week => f.write_str("week"),
            When::Month => f.write_str("month"),
            When::Year => f.write_str("year"),
            When::Between(Some(first), Some(last)) if first == last => write!(f, "{first}"),
            When::Between(Some(first), Some(last)) => write!(f, "{first}..{last}"),
            When::Between(Some(first), None) => write!(f, ">={first}"),
            When::Between(None, Some(last)) => write!(f, "<={last}"),
            // No text is read as this.
            When::Between(None, None) => Ok(()),
            When::After(date) => write!(f, ">{date}"),
            When::Before(date) => write!(f, "<{date}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Span, When, midnight};

    /// Noon on December 24, 2026.
    fn now() -> i64 {
        midnight(2026, 12, 24).unwrap() + 12 * 3_600
    }

    fn day(month: u8, day: u32) -> i64 {
        midnight(2026, month, day).unwrap()
    }

    #[test]
    fn days_are_read_as_typed() {
        for (typed, from, to) in [
            ("today", day(12, 24), i64::MAX),
            ("yesterday", day(12, 23), day(12, 24)),
            ("week", day(12, 18), i64::MAX),
            ("month", day(11, 25), i64::MAX),
            ("2026", day(1, 1), midnight(2027, 1, 1).unwrap()),
            ("2026-12", day(12, 1), midnight(2027, 1, 1).unwrap()),
            ("2026-02-28", day(2, 28), day(3, 1)),
            (">=2026-12-20", day(12, 20), i64::MAX),
            ("<=2026-11", i64::MIN, day(12, 1)),
            ("2026-01..2026-03", day(1, 1), day(4, 1)),
            (">2026-12-20", day(12, 21), i64::MAX),
            ("<2026", i64::MIN, day(1, 1)),
        ] {
            let when = When::read(typed).unwrap_or_else(|| panic!("{typed}"));
            assert_eq!(when.span(now()), Span(from, to), "{typed}");
            assert_eq!(when.to_string(), typed);
        }
    }

    #[test]
    fn what_is_no_day_is_not_read() {
        for bad in [
            "",
            "26",
            "2026-13",
            "2026-00",
            "2026-02-29",
            "2026-1-1",
            "2026-12-24-1",
            "..",
            "2026-03..2026-01",
            "soon",
            ">",
            "2026-",
            "+026",
        ] {
            assert_eq!(When::read(bad), None, "{bad}");
        }
        assert!(When::read("2028-02-29").is_some());
    }
}
