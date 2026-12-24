// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The dates a phone gives its files, `20261224T080910` (ISO 15740, 5.3.5):
//! with tenths of a second or not, and in the zone they say, `Z` or `+0100`,
//! or else by the phone's own clock, which is taken to go as this
//! computer's.

use sysapi::time::{self, Civil};

/// The seconds from 1970 until the date `said`; none for one that is no
/// date, as phones write for a file without one.
#[must_use]
pub fn seconds(said: &str) -> Option<i64> {
    let (date, rest) = said.trim().split_once('T')?;
    let clock = rest.get(..6)?;
    let part = |of: &str, from: usize, to: usize| -> Option<u32> {
        of.get(from..to).filter(|digits| digits.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()
    };
    let within = |number: u32, from: u32, to: u32| (from..=to).contains(&number).then_some(number);
    if date.len() != 8 {
        return None;
    }
    let year = within(part(date, 0, 4)?, 1970, 9999)?;
    let month = within(part(date, 4, 6)?, 1, 12)?;
    let day = within(part(date, 6, 8)?, 1, 31)?;
    let hour = within(part(clock, 0, 2)?, 0, 23)?;
    let minute = within(part(clock, 2, 4)?, 0, 59)?;
    // A leap second is the last of its minute.
    let second = within(part(clock, 4, 6)?, 0, 60)?.min(59);
    let zone = rest[6..].trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if zone.is_empty() {
        let civil =
            Civil { year: year.into(), month, day, hour, minute, second, ..Civil::default() };
        return time::from_local(&civil).ok().map(|(seconds, _)| seconds);
    }
    let of_day = i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second);
    let utc = days(year.into(), month.into(), day.into()) * 86400 + of_day;
    if zone == "Z" {
        return Some(utc);
    }
    let sign = match zone.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let zone = &zone[1..];
    let away = i64::from(part(zone, 0, 2)?) * 3600 + i64::from(part(zone, 2, 4)?) * 60;
    Some(utc - sign * away)
}

/// The days from 1970 until this date, from years of 365 days, a leap day
/// at the end of every fourth, and years that begin in March.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let leap_days = year / 4 - year / 100 + year / 400;
    year * 365 + leap_days + (month * 153 + 2) / 5 + day - 1 - 719_468
}

#[cfg(test)]
mod tests {
    use super::{days, seconds};

    #[test]
    fn a_date_with_its_zone_is_one_moment() {
        assert_eq!(seconds("19700101T000000Z"), Some(0));
        assert_eq!(seconds("20261224T080910Z"), Some(1_798_099_750));
        assert_eq!(seconds("20261224T080910.5+0100"), Some(1_798_099_750 - 3600));
        assert_eq!(seconds("20261224T080910-0730"), Some(1_798_099_750 + 7 * 3600 + 1800));
        assert_eq!(days(2000, 3, 1) - days(2000, 2, 28), 2);
        assert_eq!(days(2100, 3, 1) - days(2100, 2, 28), 1);
    }

    #[test]
    fn a_date_without_one_goes_by_this_computer() {
        let local = seconds("20261224T080910").unwrap();
        assert!((local - 1_798_099_750).abs() <= 14 * 3600);
        assert_eq!(seconds("20261224T080910.0"), Some(local));
    }

    #[test]
    fn what_is_no_date_is_none() {
        for said in [
            "",
            "T",
            "00000000T000000",
            "20261324T080910",
            "2026-12-24T08:09:10",
            "20261224",
            "20261224T0809",
            "20261224T080910Q",
            "20261224T080910+1",
            "20261224T08091é",
        ] {
            assert_eq!(seconds(said), None, "{said:?}");
        }
    }
}
