// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An instant, the same everywhere on Earth (section 14.3 of the design),
//! and what the clocks on its wall show.

use std::fmt;
use std::ops::{Add, Sub};
use std::str::FromStr;
use std::time::{Duration, SystemTime};

use jiff::Timestamp;
use jiff::civil;

use super::settings::time_settings;
use super::{Date, Time, TimeZone, Weekday};

/// Holds an instant in UTC, to the nanosecond: what `cx.now()` gives, the same
/// for every command of one batch, and fixed in a test by
/// `testing::run_at`. It holds no time zone: `date()`, `time()` and
/// `weekday()` show it in the person's, and `date_in` and `time_in` in
/// another. It reads and prints as RFC 3339 (`2026-12-12T11:32:00Z`), and
/// a text with no offset names no instant, so it does not read.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateTime(Timestamp);

/// Says why a text is not a [`DateTime`].
#[derive(Clone, Debug)]
pub struct DateTimeError(jiff::Error);

impl From<SystemTime> for DateTime {
    /// The time `time` of the computer's clock, or a file's, held within the
    /// instants there are.
    fn from(time: SystemTime) -> DateTime {
        DateTime::of_system(time)
    }
}

impl DateTime {
    /// The instant now, by the system's clock.
    pub(crate) fn now() -> DateTime {
        DateTime(Timestamp::now())
    }

    /// 1970 began: a time that was never told.
    pub(crate) const UNIX_EPOCH: DateTime = DateTime(Timestamp::UNIX_EPOCH);

    /// The instant of a file's time, held within the instants there are.
    pub(crate) fn of_system(time: SystemTime) -> DateTime {
        let before = time < SystemTime::UNIX_EPOCH;
        let end = if before { Timestamp::MIN } else { Timestamp::MAX };
        DateTime(Timestamp::try_from(time).unwrap_or(end))
    }

    /// This instant as a file's time.
    pub(crate) fn to_system(self) -> SystemTime {
        SystemTime::from(self.0)
    }

    /// The nanoseconds since 1970 began, for what counts whole parts of the
    /// clock.
    pub(crate) fn nanoseconds(self) -> i128 {
        self.0.as_nanosecond()
    }

    /// The whole seconds since 1970 began, none for an instant before it,
    /// as other programs are told a time.
    pub(crate) fn unix_seconds(self) -> u64 {
        u64::try_from(self.0.as_second()).unwrap_or(0)
    }

    /// How far ahead of UTC the clocks of `zone` are at this instant, in
    /// seconds.
    pub(crate) fn offset_seconds_in(self, zone: TimeZone) -> i32 {
        zone.to_jiff().to_offset(self.0).seconds()
    }

    /// The instant the clocks of `zone` show `time` on `date`; a time they
    /// skip is moved on by the gap, and one they repeat is taken at its
    /// first showing. At the ends of the calendar, where no instant has
    /// that wall time, the first or the last instant there is.
    pub(crate) fn on_wall(date: Date, time: Time, zone: TimeZone) -> DateTime {
        let wall = civil::DateTime::from_parts(date.to_jiff(), time.to_jiff());
        let instant = wall.to_zoned(zone.to_jiff()).map(|zoned| zoned.timestamp());
        DateTime(instant.unwrap_or(if date.year() < 0 { Timestamp::MIN } else { Timestamp::MAX }))
    }

    /// The day this instant falls on in the person's time zone.
    #[must_use]
    pub fn date(self) -> Date {
        self.date_in(time_settings().zone())
    }

    /// The time of day this instant falls on in the person's time zone.
    #[must_use]
    pub fn time(self) -> Time {
        self.time_in(time_settings().zone())
    }

    /// The day of the week this instant falls on in the person's time zone.
    #[must_use]
    pub fn weekday(self) -> Weekday {
        self.date().weekday()
    }

    /// The day this instant falls on in `zone`.
    #[must_use]
    pub fn date_in(self, zone: TimeZone) -> Date {
        Date::from_jiff(self.0.to_zoned(zone.to_jiff()).date())
    }

    /// The time of day this instant falls on in `zone`.
    #[must_use]
    pub fn time_in(self, zone: TimeZone) -> Time {
        Time::from_jiff(self.0.to_zoned(zone.to_jiff()).time())
    }

    /// The instant `duration` after this one, or the last instant there is.
    #[must_use]
    pub fn plus(self, duration: Duration) -> DateTime {
        DateTime(self.0.checked_add(duration).unwrap_or(Timestamp::MAX))
    }

    /// The instant `duration` before this one, or the first instant there
    /// is.
    #[must_use]
    pub fn minus(self, duration: Duration) -> DateTime {
        DateTime(self.0.checked_sub(duration).unwrap_or(Timestamp::MIN))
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

impl Add<Duration> for DateTime {
    type Output = DateTime;

    fn add(self, duration: Duration) -> DateTime {
        self.plus(duration)
    }
}

impl Sub<Duration> for DateTime {
    type Output = DateTime;

    fn sub(self, duration: Duration) -> DateTime {
        self.minus(duration)
    }
}

/// The time from the second instant to this one, zero when the second is
/// the later: a countdown to an instant reads zero once it has passed.
impl Sub for DateTime {
    type Output = Duration;

    fn sub(self, earlier: DateTime) -> Duration {
        self.since(earlier)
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

/// The instant as a file's time.
impl From<DateTime> for SystemTime {
    fn from(instant: DateTime) -> SystemTime {
        instant.to_system()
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

as_text!(
    DateTime,
    "an instant as RFC 3339 writes it (2026-12-08T04:58:00Z)",
    "date-time",
    DateTime::nanoseconds,
    |nanoseconds| Timestamp::from_nanosecond(nanoseconds).ok().map(DateTime)
);

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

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

    #[test]
    fn a_time_of_the_system_s_is_the_same_instant() {
        let saved = SystemTime::UNIX_EPOCH + Duration::from_millis(1_500);
        assert_eq!(DateTime::from(saved), at("1970-01-01T00:00:01.5Z"));
    }
}
