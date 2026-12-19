// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Showing values the way the person's language does (section 14.3 of the
//! design). A formatted value is a [`Text`], so it is shaped where it is
//! shown, in the person's language as it is then, and a `Text` kept in
//! state follows a change of language.
//!
//! [`duration`] is here; the rest of the family comes with the apps that
//! need it. Its words are messages with the IDs `dukui-duration-*`, which
//! a language's translation replaces to change the separators, the plural
//! forms and the way the parts of a spoken duration are joined.

use std::time::Duration;

use crate::Text;

const SECONDS_IN_MINUTE: u64 = 60;
const SECONDS_IN_HOUR: u64 = 3600;

const CLOCK_MINUTES: &str = "dukui-duration-clock-minutes = { $minutes }:{ $seconds }\n";
const CLOCK_HOURS: &str = "dukui-duration-clock-hours = { $hours }:{ $minutes }:{ $seconds }\n";
const HOURS: &str = "dukui-duration-hours = { $count ->\n    [one] { $count } hour\n   \
    *[other] { $count } hours\n}\n";
const MINUTES: &str = "dukui-duration-minutes = { $count ->\n    [one] { $count } minute\n   \
    *[other] { $count } minutes\n}\n";
const SECONDS: &str = "dukui-duration-seconds = { $count ->\n    [one] { $count } second\n   \
    *[other] { $count } seconds\n}\n";
const JOIN: &str = "dukui-duration-join = { $first } { $second }\n";

/// How [`duration`] writes a length of time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DurationStyle {
    /// As a clock counts it: "2:14", or "1:02:03" from one hour on. For a
    /// player's position or a timer on screen.
    Clock,
    /// In words: "2 minutes 14 seconds". For the screen reader, and for
    /// where a clock would be unclear.
    Spoken,
}

/// A length of time in `style`, to the whole second below it: a minute
/// and a half a second reads one minute.
#[must_use]
pub fn duration(length: Duration, style: DurationStyle) -> Text {
    let total = length.as_secs();
    let hours = total / SECONDS_IN_HOUR;
    let minutes = total / SECONDS_IN_MINUTE % SECONDS_IN_MINUTE;
    let seconds = total % SECONDS_IN_MINUTE;
    match style {
        DurationStyle::Clock => clock(hours, minutes, seconds),
        DurationStyle::Spoken => spoken(hours, minutes, seconds),
    }
}

/// A count for a message's argument. The hours of any `Duration` are fewer
/// than 2^52, so they fit.
fn count(number: u64) -> i64 {
    i64::try_from(number).expect("the parts of a Duration fit an i64")
}

/// A clock's minutes or seconds after the first part: two digits, since
/// Fluent's `NUMBER` has no minimum for the integer digits.
fn two_digits(number: u64) -> String {
    format!("{number:02}")
}

fn clock(hours: u64, minutes: u64, seconds: u64) -> Text {
    if hours == 0 {
        return Text::message_in("dukui-duration-clock-minutes", CLOCK_MINUTES)
            .arg("minutes", count(minutes))
            .arg("seconds", two_digits(seconds));
    }
    Text::message_in("dukui-duration-clock-hours", CLOCK_HOURS)
        .arg("hours", count(hours))
        .arg("minutes", two_digits(minutes))
        .arg("seconds", two_digits(seconds))
}

fn spoken(hours: u64, minutes: u64, seconds: u64) -> Text {
    let unit = |id: &'static str, source: &'static str, number: u64| {
        Text::message_in(id, source).arg("count", count(number))
    };
    let mut parts = Vec::new();
    if hours > 0 {
        parts.push(unit("dukui-duration-hours", HOURS, hours));
    }
    if minutes > 0 {
        parts.push(unit("dukui-duration-minutes", MINUTES, minutes));
    }
    // A length under a second is said in seconds, as zero of them.
    if seconds > 0 || parts.is_empty() {
        parts.push(unit("dukui-duration-seconds", SECONDS, seconds));
    }
    let mut parts = parts.into_iter();
    let first = parts.next().expect("a spoken duration has a part");
    parts.fold(first, |first, second| {
        Text::message_in("dukui-duration-join", JOIN).arg("first", first).arg("second", second)
    })
}

#[cfg(test)]
mod tests;
