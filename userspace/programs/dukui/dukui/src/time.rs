// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dates, times of day, instants and time zones (section 14.3 of the
//! design), on `jiff` with nothing of it in the API.
//!
//! A [`DateTime`] is an instant, the same everywhere; a [`Date`] and a
//! [`Time`] are what a clock on a wall shows. `date.at(time)` joins them
//! in the person's zone, which [`system::time_settings`] gives. A view that
//! reads the date or the settings is built again when the day or a setting
//! changes: [`settings::begin_batch`] tells the runtime at the start of each
//! batch.
//!
//! Every type is written as ISO 8601 and read back from it, so commands,
//! files and queries carry the same text a person sees in a log. When a
//! time zone does not load, check that `/system/resources/zoneinfo` holds
//! its file.
//!
//! [`system::time_settings`]: crate::system::time_settings

use std::fmt;

/// Has `$kind`, which is `Display` and `FromStr`, serialize as its text
/// and deserialize from it, so a value reads the same in JSON and in a
/// log. `$expected` says what a text should have been when it is not.
macro_rules! as_text {
    ($kind:ty, $expected:literal) => {
        impl ::serde::Serialize for $kind {
            fn serialize<S: ::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> ::serde::Deserialize<'de> for $kind {
            fn deserialize<D: ::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> Result<$kind, D::Error> {
                struct Text;

                impl ::serde::de::Visitor<'_> for Text {
                    type Value = $kind;

                    fn expecting(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                        f.write_str($expected)
                    }

                    fn visit_str<E: ::serde::de::Error>(self, text: &str) -> Result<$kind, E> {
                        text.parse().map_err(E::custom)
                    }
                }

                deserializer.deserialize_str(Text)
            }
        }
    };
}

mod date;
mod instant;
mod of_day;
pub(crate) mod settings;
mod zone;

pub use date::{Date, Weekday};
pub use instant::{DateTime, DateTimeError};
pub use of_day::Time;
pub use settings::{HourCycle, Measurement, Temperature, TimeSettings};
pub use zone::TimeZone;

/// Why a text is not a [`Date`], a [`Time`], a [`TimeZone`], a [`Weekday`]
/// or an [`HourCycle`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// What the text should have been, as "a date (2026-12-09)".
    expected: &'static str,
    text: String,
}

impl ParseError {
    fn new(expected: &'static str, text: &str) -> ParseError {
        ParseError { expected, text: text.to_owned() }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` is not {}", self.text.escape_debug(), self.expected)
    }
}

impl std::error::Error for ParseError {}

#[cfg(test)]
mod tests;
