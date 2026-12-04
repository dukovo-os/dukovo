// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `.sbat` section: the generation of each component a startup image is
//! made of, which lets a flawed stub be refused without a firmware update
//! (ADR 0969).
//!
//! The text is the format of shim's SBAT.md: comma-separated lines of six
//! fields with no quoting,
//!
//! ```text
//! component,generation,vendor name,package,version,url
//! ```
//!
//! and a first line that names the component `sbat` and generation 1, which
//! says what format the rest is. `ob` writes the line of `dukovo-stub`; the
//! boot manager reads it before it starts the image and compares its
//! generation with the machine's level (`SbatLevel`).
//!
//! The format is a promise of the system (dukovo-start(5)).

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// The component of the header line, whose generation is the format's.
const HEADER_COMPONENT: &str = "sbat";

/// The format this module reads.
const HEADER_GENERATION: u32 = 1;

/// How many fields a line has.
const FIELDS: usize = 6;

/// The component a startup image's stub is, whose generation `ob` raises
/// when a flaw in the stub must not be started again.
pub const STUB_COMPONENT: &str = "dukovo-stub";

/// One component's line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The component's name.
    pub component: String,
    /// Its generation, which only rises.
    pub generation: u32,
    /// Who made it.
    pub vendor: String,
    /// The package it came from.
    pub package: String,
    /// The package's version.
    pub version: String,
    /// Where to read about it.
    pub url: String,
}

/// Why `.sbat` could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SbatError {
    /// The section is not UTF-8 text.
    NotUtf8,
    /// The first line is not the header `sbat,1,...`.
    MissingHeader,
    /// A line, counted from 1, that does not have six fields.
    BadLine(usize),
    /// A line, counted from 1, whose generation is not a whole number.
    BadGeneration(usize),
}

impl fmt::Display for SbatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SbatError::NotUtf8 => f.write_str(".sbat is not UTF-8 text"),
            SbatError::MissingHeader => {
                write!(
                    f,
                    ".sbat does not start with the {HEADER_COMPONENT},{HEADER_GENERATION} line"
                )
            }
            SbatError::BadLine(line) => {
                write!(f, ".sbat line {line} does not have {FIELDS} comma-separated fields")
            }
            SbatError::BadGeneration(line) => {
                write!(f, ".sbat line {line} has a generation that is not a whole number")
            }
        }
    }
}

impl core::error::Error for SbatError {}

/// Reads the bytes of a `.sbat` section: the lines after the header, in
/// order. The NULs a section may be padded with are not part of the text,
/// and a blank line is passed over.
///
/// # Errors
///
/// [`SbatError`] for text that is not UTF-8, a first line that is not the
/// header, a line without six fields or a generation that is not a number.
pub fn parse(bytes: &[u8]) -> Result<Vec<Entry>, SbatError> {
    let text = core::str::from_utf8(bytes).map_err(|_| SbatError::NotUtf8)?;
    let mut lines = text.trim_end_matches('\0').lines().enumerate();
    let (_, header) = lines.next().ok_or(SbatError::MissingHeader)?;
    let mut header = header.split(',');
    let component = header.next();
    let generation = header.next().and_then(|field| field.parse::<u32>().ok());
    if component != Some(HEADER_COMPONENT) || generation != Some(HEADER_GENERATION) {
        return Err(SbatError::MissingHeader);
    }
    let mut entries = Vec::new();
    for (index, line) in lines.filter(|(_, line)| !line.is_empty()) {
        let number = index + 1;
        let fields: Vec<&str> = line.split(',').collect();
        let [component, generation, vendor, package, version, url] = fields[..] else {
            return Err(SbatError::BadLine(number));
        };
        let generation = generation.parse().map_err(|_| SbatError::BadGeneration(number))?;
        entries.push(Entry {
            component: component.into(),
            generation,
            vendor: vendor.into(),
            package: package.into(),
            version: version.into(),
            url: url.into(),
        });
    }
    Ok(entries)
}

/// The generation of `component` in `entries`: the lowest, if a line names
/// it more than once, so that an image is revoked when any of its lines is
/// below the level, as shim checks each line; none if no line names it.
#[must_use]
pub fn generation(entries: &[Entry], component: &str) -> Option<u32> {
    entries.iter().filter(|entry| entry.component == component).map(|entry| entry.generation).min()
}

#[cfg(test)]
mod tests;
