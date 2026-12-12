// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The instant a command runs at (section 8.4's `cx.now()`).
//!
//! It is an instant and no more: dates, zones and formatting for people
//! come with the controls that show them.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use jiff::Timestamp;

/// An instant in UTC, to the nanosecond: what `cx.now()` gives, the same
/// for every command of one batch, and fixed in a test by
/// `testing::run_at`. It reads and prints as RFC 3339
/// (`2026-12-12T11:32:00Z`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateTime(Timestamp);

/// Why a text is not a [`DateTime`].
#[derive(Clone, Debug)]
pub struct DateTimeError(jiff::Error);

impl DateTime {
    /// The instant now, by the system's clock.
    pub(crate) fn now() -> DateTime {
        DateTime(Timestamp::now())
    }

    /// How long after `earlier` this is: zero when it is not after it.
    #[must_use]
    pub fn since(self, earlier: DateTime) -> Duration {
        Duration::try_from(self.0.duration_since(earlier.0)).unwrap_or_default()
    }

    /// The instant `duration` after this one, unless it is after the
    /// year 9999.
    #[must_use]
    pub fn checked_add(self, duration: Duration) -> Option<DateTime> {
        self.0.checked_add(duration).ok().map(DateTime)
    }
}

impl fmt::Debug for DateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DateTime({})", self.0)
    }
}

impl fmt::Display for DateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl FromStr for DateTime {
    type Err = DateTimeError;

    fn from_str(text: &str) -> Result<DateTime, DateTimeError> {
        text.parse().map(DateTime).map_err(DateTimeError)
    }
}

impl fmt::Display for DateTimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not an RFC 3339 instant: {}", self.0)
    }
}

impl std::error::Error for DateTimeError {}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::DateTime;

    fn at(text: &str) -> DateTime {
        text.parse().unwrap()
    }

    #[test]
    fn an_instant_reads_and_prints_as_rfc_3339() {
        assert_eq!(at("2026-12-12T11:32:00Z").to_string(), "2026-12-12T11:32:00Z");
        assert_eq!(at("2026-12-12T04:32:00-07:00"), at("2026-12-12T11:32:00Z"));
        assert!("12/12/2026".parse::<DateTime>().is_err());
    }

    #[test]
    fn instants_order_and_measure_forward_only() {
        let (earlier, later) = (at("2026-12-12T11:32:00Z"), at("2026-12-12T11:32:01.5Z"));
        assert!(earlier < later);
        assert_eq!(later.since(earlier), Duration::from_millis(1500));
        assert_eq!(earlier.since(later), Duration::ZERO);
        assert_eq!(earlier.checked_add(Duration::from_millis(1500)), Some(later));
        assert_eq!(at("9999-12-30T00:00:00Z").checked_add(Duration::from_hours(48)), None);
    }
}
