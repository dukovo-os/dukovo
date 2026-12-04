// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `.about` section: what a startup image says of itself (ADR 0961).
//!
//! The text is `key=value` lines. The boot manager reads each image's `.about`
//! for the menu's titles (name and version) and to tell a slot's image from
//! the live image and a test image (`kind`); the stub reads its own for the
//! `image=` word on the kernel's command line. `format=1` must be there, so a
//! reader that meets a newer format refuses it rather than misreads it; keys
//! this module does not know are kept and written back, so either side may be
//! newer in what it adds.
//!
//! The format is a promise of the system (dukovo-start(5)).

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// The only format this module reads and writes.
const FORMAT: &str = "1";

/// What a startup image starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A system in a slot of an installed machine.
    Slot,
    /// The live system: Rescue, an install stick or a DVD.
    Live,
    /// A boot test's image.
    Tests,
}

impl Kind {
    /// The word `.about` writes, as `kind=` says it.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Slot => "slot",
            Kind::Live => "live",
            Kind::Tests => "tests",
        }
    }

    fn from_word(word: &str) -> Option<Kind> {
        [Kind::Slot, Kind::Live, Kind::Tests].into_iter().find(|kind| kind.as_str() == word)
    }
}

/// The contents of `.about`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About {
    /// The system's name, as the menu names it.
    pub name: Option<String>,
    /// The system's version.
    pub version: Option<String>,
    /// The release's date, `YYYY-MM-DD`.
    pub date: Option<String>,
    /// What the image starts.
    pub kind: Kind,
    /// Keys this module does not know, in the order they were read.
    pub other: Vec<(String, String)>,
}

/// Why `.about` could not be read or written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AboutError {
    /// The section is not UTF-8 text.
    NotUtf8,
    /// A line, counted from 1, that is not `key=value` or has an empty key.
    BadLine(usize),
    /// There is no `format=` line.
    MissingFormat,
    /// `format=` names a format other than 1.
    UnknownFormat,
    /// There is no `kind=` line.
    MissingKind,
    /// `kind=` is none of `slot`, `live` and `tests`.
    UnknownKind,
    /// A key or value that the text format cannot hold: a line break in
    /// either, or an `=` or nothing at all in a key.
    Unwritable(String),
}

impl fmt::Display for AboutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AboutError::NotUtf8 => f.write_str(".about is not UTF-8 text"),
            AboutError::BadLine(line) => write!(f, ".about line {line} is not key=value"),
            AboutError::MissingFormat => f.write_str(".about has no format= line"),
            AboutError::UnknownFormat => {
                write!(f, ".about is not format={FORMAT}, which is the only one this reads")
            }
            AboutError::MissingKind => f.write_str(".about has no kind= line"),
            AboutError::UnknownKind => {
                f.write_str(".about names a kind other than slot, live or tests")
            }
            AboutError::Unwritable(key) => {
                write!(f, "{key:?} cannot be written to .about: no line breaks, and no = in a key")
            }
        }
    }
}

impl core::error::Error for AboutError {}

/// Reads the bytes of a `.about` section.
///
/// A key given twice takes its last value, except `format`, which must be 1
/// every time it is given.
///
/// # Errors
///
/// [`AboutError`] for text that is not UTF-8, a line that is not `key=value`,
/// a missing or unknown `format` or `kind`.
pub fn parse(bytes: &[u8]) -> Result<About, AboutError> {
    let text = core::str::from_utf8(bytes).map_err(|_| AboutError::NotUtf8)?;
    let (mut name, mut version, mut date, mut kind) = (None, None, None, None);
    let mut other = Vec::new();
    let mut format_seen = false;
    for (index, line) in text.lines().enumerate() {
        let (key, value) = match line.split_once('=') {
            Some((key, value)) if !key.is_empty() => (key, value),
            _ => return Err(AboutError::BadLine(index + 1)),
        };
        match key {
            "format" if value == FORMAT => format_seen = true,
            "format" => return Err(AboutError::UnknownFormat),
            "kind" => kind = Some(Kind::from_word(value).ok_or(AboutError::UnknownKind)?),
            "name" => name = Some(value.into()),
            "version" => version = Some(value.into()),
            "date" => date = Some(value.into()),
            _ => other.push((key.into(), value.into())),
        }
    }
    if !format_seen {
        return Err(AboutError::MissingFormat);
    }
    Ok(About { name, version, date, kind: kind.ok_or(AboutError::MissingKind)?, other })
}

/// The text of a `.about` section for `about`.
///
/// # Errors
///
/// [`AboutError::Unwritable`] when a key or value could not be read back.
pub fn write(about: &About) -> Result<String, AboutError> {
    let mut text = String::new();
    push_line(&mut text, "format", FORMAT)?;
    for (key, value) in [("name", &about.name), ("version", &about.version), ("date", &about.date)]
    {
        if let Some(value) = value {
            push_line(&mut text, key, value)?;
        }
    }
    push_line(&mut text, "kind", about.kind.as_str())?;
    for (key, value) in &about.other {
        push_line(&mut text, key, value)?;
    }
    Ok(text)
}

fn push_line(text: &mut String, key: &str, value: &str) -> Result<(), AboutError> {
    let breaks = |part: &str| part.contains(['\n', '\r']);
    if key.is_empty() || key.contains('=') || breaks(key) || breaks(value) {
        return Err(AboutError::Unwritable(key.into()));
    }
    text.push_str(key);
    text.push('=');
    text.push_str(value);
    text.push('\n');
    Ok(())
}

#[cfg(test)]
mod tests;
