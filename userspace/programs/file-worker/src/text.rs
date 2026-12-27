// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Texts: their first lines, with the colors of the language they are in,
//! and their words.

use file_inside::{Look, Text};
use file_work::inside::{Colored, LINES_MAX, Nothing, Preview, TEXT_MAX};

use crate::given::Given;
use crate::page::Page;

mod colors;
mod encodings;
mod languages;
mod markdown;
mod tags;
#[cfg(test)]
mod tests;

use languages::Way;

/// Files whose columns line up only in a font of one width, though they are
/// in no language.
const LINED_UP: [&str; 4] = ["log", "csv", "tsv", "nfo"];

/// What files begin with that are written in letters and are no texts: PDF and
/// PostScript, whose pages nothing here draws. A person wants none of their
/// source, in a preview or among the words that are found.
const PAGES: [&[u8]; 2] = [b"%PDF-", b"%!PS"];

/// Whether the file is a text.
#[must_use]
pub fn is_one(given: &mut Given) -> bool {
    if PAGES.iter().any(|begins| given.start.starts_with(begins)) {
        return false;
    }
    let more = given.length > given.start.len() as u64;
    encodings::of(&given.start, more).is_some()
}

/// The text in the first `most` bytes of the file, and whether there are
/// more.
fn read(given: &mut Given, most: usize) -> Result<(String, bool), Nothing> {
    let (bytes, more) = given.first(most as u64)?;
    // More of the file says more of its encoding than its start did.
    let encoding = encodings::of(&bytes, more).ok_or(Nothing::Unknown)?;
    Ok((plain(&encodings::decoded(&bytes, encoding, more)), more))
}

/// The first lines of the file, in colors.
///
/// # Errors
///
/// Why there are none.
pub fn preview(mut given: Given) -> Result<Look, Nothing> {
    // UTF-16 has two bytes for what is one in UTF-8.
    let (text, more) = read(&mut given, TEXT_MAX * 2)?;
    let language = languages::of(&given.name, &text);
    let mut colored = if language.is_some_and(|language| language.way == Way::Markdown) {
        let mut page = Page::new(LINES_MAX, TEXT_MAX);
        markdown::write(&text, &mut page);
        page.colored()
    } else {
        let mut first = up_to(&text, TEXT_MAX);
        if let Some((end, _)) = first.match_indices('\n').nth(LINES_MAX - 1) {
            first = &first[..end];
        }
        let parts = language.map_or_else(Vec::new, |language| colors::of(first, language));
        let code = language.is_some() || LINED_UP.contains(&given.ending().as_str());
        let more = !text[first.len()..].trim().is_empty();
        Some(Colored { text: first.to_owned(), parts, code, more })
    }
    .filter(|colored| !colored.text.trim().is_empty())
    .ok_or(Nothing::Unknown)?;
    colored.more |= more;
    let preview = Preview { text: Some(colored), ..Preview::default() };
    Ok(Look { preview, pixels: Vec::new(), names: Vec::new() })
}

/// The words of the file, `most` bytes at the most.
///
/// # Errors
///
/// Why there are none.
pub fn words(mut given: Given, most: usize) -> Result<Text, Nothing> {
    // Tags and marks are no words, and UTF-16 has more bytes.
    let (mut text, more) = read(&mut given, most.saturating_mul(4))?;
    let mut page = Page::new(usize::MAX, most);
    let title = match languages::of(&given.name, &text).map(|language| language.way) {
        Some(Way::Markdown) => markdown::write(&text, &mut page),
        Some(Way::Tags) => tags::titled(&text, &mut page),
        _ => {
            let first = up_to(&text, most).len();
            let is_cut = first < text.len();
            text.truncate(first);
            return Ok(Text { text, title: None, more: more || is_cut });
        }
    };
    let (text, is_cut) = page.words();
    Ok(Text { text, title, more: more || is_cut })
}

/// The start of `text`, `most` bytes at the most.
fn up_to(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}

/// `text` with lines that end in one way, and without what only a terminal
/// or a printer reads.
fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '\r' => {
                letters.next_if_eq(&'\n');
                plain.push('\n');
            }
            // A color for a terminal, as logs have them.
            '\u{1b}' if letters.next_if_eq(&'[').is_some() => {
                while letters.next_if(|it| matches!(it, ' '..='?')).is_some() {}
                letters.next_if(|it| matches!(it, '@'..='~'));
            }
            // Bold, as manual pages are printed: a letter over itself.
            '\u{8}' if !plain.ends_with('\n') => {
                plain.pop();
            }
            '\n' | '\t' => plain.push(letter),
            letter if letter.is_control() => {}
            letter => plain.push(letter),
        }
    }
    plain
}
