// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a command's arguments and a query's answer are written where they
//! leave the app (sections 9.4 and 27.5 of the design).
//!
//! [`Value`] is a type the commands folder can name, as serde sees it, and
//! it has two forms:
//!
//! - **For people and clients** (JSON, a stored model's TOML): an integer of
//!   64 or 128 bits as decimal digits in a string, since JavaScript loses
//!   precision past 2^53; dates, times and durations as ISO 8601.
//! - **For DukUI** (`write` and `read` here): deterministic CBOR, RFC 8949
//!   section 4.2, in which a value has exactly one encoding, so two
//!   commands are equal exactly when their IDs and bytes are, in every
//!   language.
//!
//! A type tells the two apart by serde's `is_human_readable`. A Rust app's
//! own commands stay Rust values inside the app, so only what reaches
//! another program is ever encoded.
//!
//! The encoding of each type, as `write` makes it and `read` takes it:
//!
//! | Type | CBOR |
//! | --- | --- |
//! | An integer | An integer, in its shortest form; past 64 bits, a bignum |
//! | `f32`, `f64` | A float of its own width, never shortened, `-0.0` as `0.0` |
//! | Text, `char`, `decimal`, `url`, a name | Text |
//! | `rich-text` | Text: its JSON |
//! | `date` | Days from 1970-01-01 |
//! | `time` | Nanoseconds from midnight |
//! | `date-time` | Nanoseconds from 1970-01-01T00:00Z |
//! | `duration` | Nanoseconds |
//! | `option` | Null, or the value |
//! | `keys`, `list`, `tuple` | An array |
//! | A record, a command's arguments | A map of its fields by name |
//! | A plain variant | Its name |
//! | A variant with fields | A map of its name to the map of its fields |
//!
//! NaN and an option directly inside an option have no encoding, so `write`
//! refuses them.

#[cfg(any(test, feature = "unstable-dynamic"))]
mod diagnostic;
#[cfg(any(test, feature = "unstable-dynamic"))]
mod read;
mod value;
#[cfg(any(test, feature = "unstable-dynamic"))]
mod write;

pub(crate) use value::DIGITS;
pub use value::{In, Out, Value, read_newtype};
#[cfg(any(test, feature = "unstable-dynamic"))]
pub(crate) use {diagnostic::Diagnostic, read::read_with, write::write_with};
#[cfg(any(test, feature = "unstable-dynamic"))]
pub use {read::DecodeError, write::EncodeError};

/// How deep values nest at most, so bytes from outside cannot use up the
/// stack. No type of DukUI's nests past a few levels.
#[cfg(any(test, feature = "unstable-dynamic"))]
const DEEPEST: u8 = 64;

/// How long an encoding is at most.
#[cfg(any(test, feature = "unstable-dynamic"))]
const LONGEST: usize = 16 << 20;

/// How many items the lists of a value hold at most, all of them together
/// and with the fields that a reader adds to them. A record whose fields all
/// have a default is one byte when none is there, so without this bound a
/// message could make the app hold a hundred times its length.
#[cfg(any(test, feature = "unstable-dynamic"))]
const MOST_ITEMS: usize = 1 << 20;

/// DukUI's own tags, which let the encoding grow (section 40.3).
#[cfg(any(test, feature = "unstable-dynamic"))]
mod tag {
    use std::ops::RangeInclusive;

    /// RFC 8949's tags for an integer past 64 bits.
    pub(super) const BIG: u64 = 2;
    /// The same for a negative one.
    pub(super) const BIG_NEGATIVE: u64 = 3;

    /// A tag that a reader who does not know it may skip: it reads the
    /// value inside as if it had no tag.
    pub(super) const SKIPPED: RangeInclusive<u64> = 0x5474_0000..=0x5474_ffff;

    /// A tag that a reader who does not know it must refuse. Its low two
    /// bytes are the major and the minor version of the DukUI that reads
    /// it.
    pub(super) const NEEDS: RangeInclusive<u64> = 0x5475_0000..=0x5475_ffff;
}

#[cfg(test)]
mod tests;
