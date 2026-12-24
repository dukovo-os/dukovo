// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A time of day.

use std::fmt;
use std::str::FromStr;

use jiff::civil;

use super::ParseError;

const SECONDS_IN_MINUTE: u32 = 60;
const SECONDS_IN_HOUR: u32 = 3600;
const SECONDS_IN_DAY: u32 = 24 * SECONDS_IN_HOUR;
const NANOSECONDS_IN_SECOND: i128 = 1_000_000_000;

/// Holds a time of day to the second, as a clock shows it: from 00:00 to 23:59:59,
/// with no day and no zone. It prints and reads as `09:00`, or `09:00:30`
/// when it has seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time {
    /// Seconds after midnight, below a day's.
    seconds: u32,
}

impl Time {
    /// Midnight, 00:00, the start of a day.
    pub const MIDNIGHT: Time = Time { seconds: 0 };

    /// `hour` (0 to 23) and `minute` (0 to 59). It is a `const fn`, so a
    /// time out of range in a constant stops the build.
    ///
    /// # Panics
    ///
    /// When `hour` or `minute` is out of range.
    #[must_use]
    pub const fn new(hour: u8, minute: u8) -> Time {
        assert!(hour < 24, "an hour is from 0 to 23");
        assert!(minute < 60, "a minute is from 0 to 59");
        Time { seconds: hour as u32 * SECONDS_IN_HOUR + minute as u32 * SECONDS_IN_MINUTE }
    }

    /// This time with its second set to `second` (0 to 59).
    ///
    /// # Panics
    ///
    /// When `second` is out of range.
    #[must_use]
    pub const fn with_second(self, second: u8) -> Time {
        assert!(second < 60, "a second is from 0 to 59");
        Time { seconds: self.seconds - self.seconds % SECONDS_IN_MINUTE + second as u32 }
    }

    /// The time this many nanoseconds after midnight, if it is one to the
    /// second.
    fn of_nanoseconds(count: i128) -> Option<Time> {
        let seconds = u32::try_from(count / NANOSECONDS_IN_SECOND).ok()?;
        let whole = count >= 0 && count % NANOSECONDS_IN_SECOND == 0;
        (whole && seconds < SECONDS_IN_DAY).then_some(Time { seconds })
    }

    pub(crate) fn to_jiff(self) -> civil::Time {
        civil::time(
            i8::try_from(self.hour()).expect("an hour fits an i8"),
            i8::try_from(self.minute()).expect("a minute fits an i8"),
            i8::try_from(self.second()).expect("a second fits an i8"),
            0,
        )
    }

    pub(crate) fn from_jiff(time: civil::Time) -> Time {
        let (hour, minute, second) = (time.hour(), time.minute(), time.second());
        Time {
            seconds: u32::from(hour.cast_unsigned()) * SECONDS_IN_HOUR
                + u32::from(minute.cast_unsigned()) * SECONDS_IN_MINUTE
                + u32::from(second.cast_unsigned()),
        }
    }

    /// The seconds from midnight to this time.
    pub(crate) const fn seconds(self) -> u32 {
        self.seconds
    }

    /// The hour, from 0 to 23.
    #[must_use]
    pub const fn hour(self) -> u8 {
        (self.seconds / SECONDS_IN_HOUR) as u8
    }

    /// The minute, from 0 to 59.
    #[must_use]
    pub const fn minute(self) -> u8 {
        (self.seconds / SECONDS_IN_MINUTE % SECONDS_IN_MINUTE) as u8
    }

    /// The second, from 0 to 59.
    #[must_use]
    pub const fn second(self) -> u8 {
        (self.seconds % SECONDS_IN_MINUTE) as u8
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.hour(), self.minute())?;
        if self.second() != 0 {
            write!(f, ":{:02}", self.second())?;
        }
        Ok(())
    }
}

impl FromStr for Time {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Time, ParseError> {
        let parsed = match text.split(':').collect::<Vec<_>>()[..] {
            [hour, minute] => field(hour, 24).zip(field(minute, 60)).map(|(h, m)| Time::new(h, m)),
            [hour, minute, second] => field(hour, 24)
                .zip(field(minute, 60))
                .zip(field(second, 60))
                .map(|((hour, minute), second)| Time::new(hour, minute).with_second(second)),
            _ => None,
        };
        parsed.ok_or_else(|| ParseError::new("a time of day (09:00 or 09:00:30)", text))
    }
}

/// A part of a time as ISO 8601 writes it: two digits below `limit`.
fn field(digits: &str, limit: u8) -> Option<u8> {
    let two_digits = digits.len() == 2 && digits.bytes().all(|byte| byte.is_ascii_digit());
    two_digits.then(|| digits.parse().ok()).flatten().filter(|&value| value < limit)
}

as_text!(
    Time,
    "a time of day as ISO 8601 writes it (09:00)",
    "time",
    |time: Time| i128::from(time.seconds) * NANOSECONDS_IN_SECOND,
    Time::of_nanoseconds
);
