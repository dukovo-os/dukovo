// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The time, as `dukovo` keeps and says it: seconds since 1970 in files, and
//! the person's own clock in what they read.

use std::time::{SystemTime, UNIX_EPOCH};

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// The seconds from the start of 1970 to now.
#[must_use]
pub fn now() -> u64 {
    seconds(SystemTime::now())
}

/// The seconds from the start of 1970 to `time`, none for one before it.
#[must_use]
pub fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// `seconds` after 1970 in the zone `zone`, written by `format`.
fn written(seconds: u64, zone: TimeZone, format: &str) -> String {
    // Seconds that no calendar holds are those of its last moment.
    let time = i64::try_from(seconds)
        .ok()
        .and_then(|seconds| Timestamp::from_second(seconds).ok())
        .unwrap_or(Timestamp::MAX);
    time.to_zoned(zone).strftime(format).to_string()
}

/// The day of `seconds` after 1970 in UTC, `2026-12-23`.
#[must_use]
pub fn date(seconds: u64) -> String {
    written(seconds, TimeZone::UTC, "%Y-%m-%d")
}

/// The moment `seconds` after 1970 as RFC 3339 writes it, in UTC.
#[must_use]
pub fn rfc3339(seconds: u64) -> String {
    written(seconds, TimeZone::UTC, "%Y-%m-%dT%H:%M:%SZ")
}

/// The time of day of the person's own clock, `21:41:07`.
#[must_use]
pub fn clock(seconds: u64) -> String {
    written(seconds, TimeZone::system(), "%H:%M:%S")
}

/// The day of the person's own calendar, `December 20`.
#[must_use]
pub fn day(seconds: u64) -> String {
    written(seconds, TimeZone::system(), "%B %-d")
}

/// A moment of the person's own clock that a file's name can hold,
/// `20261223-214107`.
#[must_use]
pub fn stamp(seconds: u64) -> String {
    written(seconds, TimeZone::system(), "%Y%m%d-%H%M%S")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_is_written_as_rfc_3339_and_as_a_day() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(315_532_800), "1980-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_399), "2000-02-28T23:59:59Z");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(date(1_798_000_000), "2026-12-23");
    }

    #[test]
    fn the_person_s_clock_has_hours_minutes_and_seconds() {
        let shape: String = clock(1_798_000_000)
            .chars()
            .map(|c| if c.is_ascii_digit() { '0' } else { c })
            .collect();
        assert_eq!(shape, "00:00:00");
        assert_eq!(stamp(1_798_000_000).len(), "20261223-214107".len());
        assert!(day(1_798_000_000).starts_with("December "));
    }
}
