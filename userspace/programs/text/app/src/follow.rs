// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Following a log (design section 9): what is added to the file is added to
//! the text, without reading the rest again.
//!
//! The window asks [`look`] once a second on the blocking pool and gives the
//! answer to [`Follow::add`], which says what to put at the text's end. A
//! file that is shorter than what was read, or another one under the same
//! name, is a log that began anew: it is followed from its start.

use std::ops::Range;
use std::path::PathBuf;

use dukui::document::{Encoding, LegacyEncoding, LineEnding};
use dukui::prelude::*;
use dukui::{FileErrorKind, TextDocument};

use crate::file::Form;

/// The most bytes that one look takes. What is more comes with the next.
const LOOK_MOST: u64 = 4 << 20;

/// The most bytes of text that are kept. The oldest lines go first.
pub const HELD_MOST: usize = 40_000_000;

/// How much of [`HELD_MOST`] is left when the oldest lines go, so that they
/// do not go with every line that comes.
const HELD_AGAIN: usize = 20_000_000;

/// What a look found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// These bytes follow those that were read, in the file made then.
    More {
        /// The bytes.
        bytes: Vec<u8>,
        /// When the file was made, where the disk says so.
        made: Option<DateTime>,
    },
    /// The log began anew.
    Anew,
}

/// How far a log is read: where the next look goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    place: PathBuf,
    /// When the file that was read was made, to see that another took its
    /// name.
    made: Option<DateTime>,
    /// How many of its bytes are in the text.
    read: u64,
}

impl Spot {
    /// After the first `read` bytes of the file at `place`.
    #[must_use]
    pub fn new(place: PathBuf, read: u64) -> Spot {
        Spot { place, made: None, read }
    }
}

/// A log that is followed.
#[derive(Debug)]
pub struct Follow {
    spot: Spot,
    form: Form,
    /// The bytes of a letter, or of a line's end, that is not whole yet.
    cut: Vec<u8>,
    /// Whether the text's end is in view, so that new lines show.
    pub at_end: bool,
    /// How many lines came while the person looked elsewhere.
    pub unseen: usize,
}

impl Follow {
    /// Follows `file`, of which `read` bytes are in the text, unless it is
    /// spelled in an encoding whose letters are pairs of bytes.
    #[must_use]
    pub fn new(file: &FileRef, read: u64, form: Form) -> Option<Follow> {
        can_follow(form).then(|| Follow {
            spot: Spot::new(file.place(), read),
            form,
            cut: Vec::new(),
            at_end: true,
            unseen: 0,
        })
    }

    /// How far it is read.
    #[must_use]
    pub fn spot(&self) -> &Spot {
        &self.spot
    }

    /// How many bytes of the file are in the text.
    #[must_use]
    pub fn read(&self) -> u64 {
        self.spot.read
    }

    /// The text that `found` adds, which a look from [`Follow::spot`] found,
    /// of a log that began anew after `mark`.
    pub fn add(&mut self, found: Found, mark: &str) -> String {
        let bytes = match found {
            Found::More { bytes, made } => {
                self.spot.made = made;
                bytes
            }
            Found::Anew => {
                (self.spot.made, self.spot.read) = (None, 0);
                self.cut.clear();
                return format!("{mark}\n");
            }
        };
        self.spot.read += bytes.len() as u64;
        let mut all = std::mem::take(&mut self.cut);
        all.extend(bytes);
        self.cut = all.split_off(all.len() - unfinished(&all, self.form.encoding));
        let text = match self.form.encoding {
            Encoding::Legacy(legacy) => in_legacy(&all, legacy),
            _ => String::from_utf8_lossy(&all).into_owned(),
        };
        let text =
            if self.form.ending == LineEnding::CrLf { text.replace("\r\n", "\n") } else { text };
        if !self.at_end {
            self.unseen += text.matches('\n').count();
        }
        text
    }
}

/// Whether a file that is spelled so can be followed: each byte or letter of
/// it stands for itself.
#[must_use]
pub fn can_follow(form: Form) -> bool {
    match form.encoding {
        Encoding::Utf16Le | Encoding::Utf16Be => false,
        Encoding::Legacy(legacy) => {
            let name = legacy.name().to_ascii_lowercase();
            name.starts_with("windows-") || name.starts_with("koi8")
        }
        _ => true,
    }
}

/// Looks for more than what is read.
///
/// # Errors
///
/// When the file cannot be read. While a log is moved away and the next one
/// is not there yet, there is nothing more.
pub fn look(from: &Spot) -> Result<Found, FileError> {
    let Spot { ref place, made, read } = *from;
    let there = FileRef::at(place);
    let info = match there.metadata_blocking() {
        Ok(info) => info,
        Err(error) if error.kind() == FileErrorKind::NotFound => {
            return Ok(Found::More { bytes: Vec::new(), made });
        }
        Err(error) => return Err(error),
    };
    let size = info.size();
    if size < read || made.is_some() && info.created() != made {
        return Ok(Found::Anew);
    }
    let bytes = there.read_part_blocking(read..size.min(read + LOOK_MOST))?;
    Ok(Found::More { bytes, made: info.created() })
}

/// The oldest lines of `text`, when it is too long to keep them.
#[must_use]
pub fn oldest(text: &TextDocument) -> Option<Range<usize>> {
    (text.len() > HELD_MOST).then(|| 0..text.line_start(text.line_of(text.len() - HELD_AGAIN)))
}

/// How many bytes at the end of `bytes` are part of something that is not
/// whole: a letter in UTF-8, or a carriage return before a line feed.
fn unfinished(bytes: &[u8], encoding: Encoding) -> usize {
    if bytes.ends_with(b"\r") {
        return 1;
    }
    if matches!(encoding, Encoding::Legacy(_)) {
        return 0;
    }
    match std::str::from_utf8(&bytes[bytes.len().saturating_sub(3)..]) {
        Err(error) if error.error_len().is_none() => bytes.len().min(3) - error.valid_up_to(),
        // The three bytes may begin within a letter.
        Err(_) => (1..=3)
            .find(|back| bytes.len().checked_sub(*back).is_some_and(|at| bytes[at] >= 0xc0))
            .filter(|back| bytes[bytes.len() - back].leading_ones() as usize > *back)
            .unwrap_or(0),
        Ok(_) => 0,
    }
}

fn in_legacy(bytes: &[u8], legacy: LegacyEncoding) -> String {
    TextDocument::decode_with_fallback(bytes, legacy).into_document().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn following(form: Form) -> Follow {
        Follow::new(&FileRef::at("/nowhere/shop.log"), 0, form).unwrap()
    }

    fn more(follow: &mut Follow, bytes: &[u8]) -> String {
        follow.add(Found::More { bytes: bytes.to_vec(), made: None }, "")
    }

    #[test]
    fn a_letter_and_a_line_break_that_come_in_two_parts_are_put_together() {
        let mut follow = following(Form { ending: LineEnding::CrLf, ..Form::default() });
        let whole = "Größe €5 😀\r\nzwei\r\n".as_bytes();
        for cut in 0..whole.len() {
            let text = more(&mut follow, &whole[..cut]) + &more(&mut follow, &whole[cut..]);
            assert_eq!(text, "Größe €5 😀\nzwei\n", "cut at {cut}");
        }
    }

    #[test]
    fn lines_that_come_while_the_person_looks_elsewhere_are_counted() {
        let mut follow = following(Form::default());
        more(&mut follow, b"one\n");
        follow.at_end = false;
        more(&mut follow, b"two\nthree\n");
        assert_eq!(follow.unseen, 2);
    }

    #[test]
    fn a_log_that_began_anew_is_followed_from_its_start_after_a_line_between() {
        let mut follow = following(Form::default());
        more(&mut follow, b"one\n");
        assert_eq!(follow.add(Found::Anew, "-- anew --"), "-- anew --\n");
        assert_eq!(follow.read(), 0);
    }

    #[test]
    fn a_file_of_pairs_of_bytes_is_not_followed() {
        assert!(!can_follow(Form { encoding: Encoding::Utf16Le, ..Form::default() }));
        assert!(can_follow(Form::default()));
    }
}
