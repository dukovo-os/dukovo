// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Showing values the way the person's language does (section 14.3 of the
//! design). A formatted value is a [`Text`], so it is shaped where it is
//! shown, in the person's language as it is then, and a `Text` kept in
//! state follows a change of language.
//!
//! Each formatter is a message of DukUI's own (`dukui-format-*`,
//! `dukui-duration-*`), and numbers, dates and lists go through Fluent
//! functions backed by ICU4X, so a language's translation can replace the
//! words around a value and the language's data gives the value its form.

mod currency;
mod date;
mod file;
mod list;
mod locale;
mod measure;
mod name;
mod number;
mod relative;

use std::time::Duration;

use crate::Text;
pub use crate::collate::{sort_key, sort_key_in};

pub(crate) use currency::CURRENCY;
pub use currency::currency;
pub(crate) use date::{DATETIME, Wanted, Written, written_with_parts};
pub use date::{
    DateStyle, Width, date, full_month_day, long_month_day, month, month_day, month_year, time,
    time_with_seconds, weekday,
};
pub use file::{day, file_name, file_size, when};
pub(crate) use list::LIST;
pub use list::list;
pub(crate) use locale::{locale_of, written_in};
pub use measure::{Measure, Unit, measure};
pub use name::{NameStyle, PersonName, person_name};
pub(crate) use number::render as render_number;
pub use number::{bytes, decimal_point, in_words, number, percent};
pub use relative::relative;

const SECONDS_IN_MINUTE: u64 = 60;
const SECONDS_IN_HOUR: u64 = 3600;

// A clock is written from the left in every language. The marks U+2068 and
// U+2069 around the whole keep its parts in this order where the text around
// it runs from the right.
const CLOCK_MINUTES: &str = "dukui-duration-clock-minutes = \
    \u{2068}{ $minutes }:{ NUMBER($seconds, minimumIntegerDigits: 2) }\u{2069}\n";
const CLOCK_HOURS: &str = "dukui-duration-clock-hours = \
    \u{2068}{ NUMBER($hours, useGrouping: \"false\") }:{ NUMBER($minutes, minimumIntegerDigits: 2) }:\
    { NUMBER($seconds, minimumIntegerDigits: 2) }\u{2069}\n";
const HOURS: &str = "dukui-duration-hours = { $count ->\n    [one] { $count } hour\n   \
    *[other] { $count } hours\n}\n";
const MINUTES: &str = "dukui-duration-minutes = { $count ->\n    [one] { $count } minute\n   \
    *[other] { $count } minutes\n}\n";
const SECONDS: &str = "dukui-duration-seconds = { $count ->\n    [one] { $count } second\n   \
    *[other] { $count } seconds\n}\n";
const JOIN: &str = "dukui-duration-join = { $first } { $second }\n";

/// Says how [`duration`] writes a length of time.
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

/// Writes a length of time in `style`, to the whole second below it: 61.5
/// seconds read as one minute and one second.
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

fn clock(hours: u64, minutes: u64, seconds: u64) -> Text {
    if hours == 0 {
        return Text::message_in("dukui-duration-clock-minutes", CLOCK_MINUTES)
            .arg("minutes", count(minutes))
            .arg("seconds", count(seconds));
    }
    Text::message_in("dukui-duration-clock-hours", CLOCK_HOURS)
        .arg("hours", count(hours))
        .arg("minutes", count(minutes))
        .arg("seconds", count(seconds))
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
mod shown_tests;
#[cfg(test)]
mod tests;
