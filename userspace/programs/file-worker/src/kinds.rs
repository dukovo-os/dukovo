// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which reader a file goes to. Its first bytes say what it is; its name
//! is asked only where they do not, as with a text.

use file_inside::{Look, Pixels, Text};
use file_work::inside::Nothing;

use crate::given::Given;
use crate::{archives, fonts, office, pictures, songs, text};

/// The readers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// [`pictures`].
    Picture,
    /// [`songs`].
    Song,
    /// [`fonts`].
    Font,
    /// [`office`]: documents that are ZIP files too.
    Document,
    /// [`archives`].
    Archive,
    /// [`text`].
    Text,
}

/// The kind of `given`; none for one that nothing here reads.
#[must_use]
pub fn of(given: &mut Given) -> Option<Kind> {
    // The more a kind's first bytes say, the earlier it is asked.
    if pictures::is_one(&given.start) {
        Some(Kind::Picture)
    } else if fonts::is_one(&given.start) {
        Some(Kind::Font)
    } else if office::is_one(given) {
        Some(Kind::Document)
    } else if archives::is_one(given) {
        Some(Kind::Archive)
    } else if songs::is_one(given) {
        Some(Kind::Song)
    } else if text::is_one(given) {
        Some(Kind::Text)
    } else {
        None
    }
}

/// A picture of the file, no side longer than `side`.
///
/// # Errors
///
/// Why there is none.
pub fn picture(mut given: Given, side: u32) -> Result<Pixels, Nothing> {
    match of(&mut given) {
        Some(Kind::Picture) => pictures::picture(given, side),
        Some(Kind::Song) => songs::picture(given, side),
        Some(Kind::Font) => fonts::picture(given, side),
        Some(Kind::Document) => office::picture(given, side),
        Some(Kind::Archive | Kind::Text) | None => Err(Nothing::Unknown),
    }
}

/// What a preview shows of the file.
///
/// # Errors
///
/// Why there is nothing.
pub fn preview(mut given: Given, side: u32) -> Result<Look, Nothing> {
    match of(&mut given) {
        Some(Kind::Picture) => pictures::preview(given, side),
        Some(Kind::Song) => songs::preview(given, side),
        Some(Kind::Font) => fonts::preview(given, side),
        Some(Kind::Document) => office::preview(given, side),
        Some(Kind::Archive) => archives::preview(given),
        Some(Kind::Text) => text::preview(given),
        None => Err(Nothing::Unknown),
    }
}

/// The words of the file, `most` bytes at the most.
///
/// # Errors
///
/// Why there are none.
pub fn words(mut given: Given, most: usize) -> Result<Text, Nothing> {
    match of(&mut given) {
        Some(Kind::Song) => songs::words(given, most),
        Some(Kind::Document) => office::words(given, most),
        Some(Kind::Text) => text::words(given, most),
        Some(Kind::Picture | Kind::Font | Kind::Archive) | None => Err(Nothing::Unknown),
    }
}
