// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The index of the system's fonts, dukovo-font-index(5) (ADR 1025).
//!
//! The image build writes the index after the font ports install, and the
//! catalog step writes it again when it installs a font bundle: one entry
//! for each face, with its family, style, weight, width, the scripts its
//! `cmap` covers, its file and its number in that file. DukUI reads the
//! index at a program's start instead of opening every font file, and
//! reads a face's file only the first time text needs it (`dukui-text`).
//!
//! # The file
//!
//! `/system/resources/fonts/index` ([`PATH`]) is little-endian throughout,
//! in three parts: a header, the faces, and the strings.
//!
//! The header is 24 bytes:
//!
//! | Offset | Size | Field |
//! | --- | --- | --- |
//! | 0 | 8 | The magic, `DKFONTIX` in ASCII. |
//! | 8 | 4 | The format's version, 1 ([`VERSION`]). A reader refuses any other. |
//! | 12 | 4 | How many faces follow. |
//! | 16 | 4 | How many bytes the strings take. |
//! | 20 | 4 | The CRC-32 (IEEE 802.3, as zlib computes it) of every byte after the header. |
//!
//! Each face is 36 bytes, sorted by family, then style, weight, width,
//! file and number, so the same fonts always give the same file:
//!
//! | Offset | Size | Field |
//! | --- | --- | --- |
//! | 0 | 8 | The family: a string (below). From the `name` table's typographic family (ID 16), or its family (ID 1) where it has none. |
//! | 8 | 8 | The file: a string, the path of the font file relative to the fonts folder, its parts joined by `/`. No part is empty, `.` or `..`. |
//! | 16 | 8 | The scripts: a string of ISO 15924 tags, four letters each (`ArabLatn`), sorted. |
//! | 24 | 4 | The face's number in its file: 0 in a `.ttf` or `.otf`, its place in a `.ttc`. |
//! | 28 | 2 | The weight, `OS/2`'s `usWeightClass` (400 regular, 700 bold). |
//! | 30 | 2 | The width, `OS/2`'s `usWidthClass` (5 normal). |
//! | 32 | 1 | The style: 0 normal, 1 italic, 2 oblique. |
//! | 33 | 1 | Flags: bit 0 set for a monospaced face (`post`'s `isFixedPitch`); the other bits are 0. |
//! | 34 | 2 | 0. |
//!
//! A string is two 4-byte numbers: where it starts in the strings and how
//! many bytes it takes. The strings follow the faces, are UTF-8, and are
//! each stored once however many faces name them. Nothing follows the
//! strings.
//!
//! A reader refuses a file with another magic or version, a length that is
//! not the one the counts give, a checksum that does not match, a string
//! outside the strings or not UTF-8, a file path that leaves the fonts
//! folder, a script that is not four ASCII letters, a style past 2, a flag
//! or a reserved bit that is set, or faces out of order.
//!
//! # Scripts
//!
//! A face covers a script when its `cmap` maps a code point of that script
//! and more than half of a small set of letters common in that script,
//! which the crate's `scripts` module lists: a face that has a few Greek
//! letters for mathematics does not cover Greek.
//!
//! Characters of no script have the tags that ISO 15924 has for them:
//! [`SYMBOLS`] on a face with most of the common arrows, signs of mathematics,
//! or shapes and marks, and [`EMOJI`] on one that paints most of the common
//! emoji in colors (`COLR`).
//!
//! When text shows in the wrong font, list the index with the faces'
//! scripts (`Index::read` and `Index::faces`), and compare it with the
//! fonts folder: a face installed after the index was written is missing
//! from it.
#![forbid(unsafe_code)]

pub mod folders;
mod format;
pub mod gather;
pub mod more;
mod scan;
mod scripts;

use std::fmt;
use std::path::PathBuf;

pub use scan::{describe, holds};
pub use scripts::{EMOJI, SYMBOLS};

/// Where the image has the index of its own fonts, beside them.
pub const PATH: &str = "/system/resources/fonts/index";

/// The version of the format this crate reads and writes.
pub const VERSION: u32 = 1;

/// The system's fonts, one entry for each face.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    faces: Vec<Face>,
}

/// A face of a font file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Face {
    /// The family's name, as text names it (`Noto Sans`).
    pub family: String,
    /// Upright, italic or oblique.
    pub style: Style,
    /// `OS/2`'s `usWeightClass`: 400 is regular, 700 bold.
    pub weight: u16,
    /// `OS/2`'s `usWidthClass`: 5 is normal, lower is narrower.
    pub width: u16,
    /// The ISO 15924 tags of the scripts the face covers, sorted.
    pub scripts: Vec<[u8; 4]>,
    /// The font file, relative to the fonts folder.
    pub file: PathBuf,
    /// The face's number in its file.
    pub index: u32,
    /// Every glyph takes one width.
    pub monospace: bool,
}

/// The slant of a face.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Style {
    /// Upright.
    Normal,
    /// Drawn slanted, as its own letter forms.
    Italic,
    /// The upright letters slanted.
    Oblique,
}

/// Why an index could not be read or made.
#[derive(Debug)]
pub enum IndexError {
    /// The bytes are not an index this reader can trust; the text says
    /// what is wrong with them.
    Malformed(&'static str),
    /// The index was written by a newer format than this reader knows.
    Version(u32),
    /// A folder or a font file could not be read.
    Io(PathBuf, std::io::Error),
    /// A font file holds no face that reads, or a face lacks what the
    /// index needs; the text says what.
    Font(PathBuf, String),
}

impl fmt::Display for IndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(why) => write!(f, "the font index is damaged: {why}"),
            Self::Version(version) => write!(
                f,
                "the font index is of version {version}, and this program reads version \
                 {VERSION}: write it again with this system's font-index"
            ),
            Self::Io(path, error) => write!(f, "{}: {error}", path.display()),
            Self::Font(path, why) => write!(f, "{}: {why}", path.display()),
        }
    }
}

impl std::error::Error for IndexError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(_, error) => Some(error),
            _ => None,
        }
    }
}

impl Index {
    /// An index of `faces`, sorted as the file keeps them.
    #[must_use]
    pub fn new(mut faces: Vec<Face>) -> Index {
        for face in &mut faces {
            face.scripts.sort_unstable();
            face.scripts.dedup();
        }
        faces.sort_by(format::order);
        Index { faces }
    }

    /// The index in `bytes`, as [`Index::write`] wrote it.
    ///
    /// # Errors
    ///
    /// [`IndexError::Version`] for an index of another version, and
    /// [`IndexError::Malformed`] for bytes that are not an index of this
    /// version, whole and as written.
    pub fn read(bytes: &[u8]) -> Result<Index, IndexError> {
        format::read(bytes)
    }

    /// The index as its file holds it: the same faces give the same bytes
    /// on every run.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        format::write(&self.faces)
    }

    /// The faces of every `.ttf`, `.otf` and `.ttc` file in `fonts` and the
    /// folders below it.
    ///
    /// # Errors
    ///
    /// [`IndexError::Io`] for a folder or file that cannot be read, and
    /// [`IndexError::Font`] for a font file that is damaged or that lacks a
    /// family name: an index that left it out would hide it.
    pub fn scan(fonts: &std::path::Path) -> Result<Index, IndexError> {
        scan::scan(fonts).map(Index::new)
    }

    /// The faces, by family, then style, weight, width, file and number.
    #[must_use]
    pub fn faces(&self) -> &[Face] {
        &self.faces
    }
}

#[cfg(test)]
mod tests;
