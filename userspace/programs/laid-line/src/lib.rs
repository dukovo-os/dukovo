// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A line that an app puts at the shell's prompt (ADR 1479): what such a
//! line may hold, and the messages by which it gets there.
//!
//! The line is shown and never run: the person presses Enter. So it must be
//! seen whole, as it is, which [`Line::new`] is the one check of. Each
//! program that hands a line on makes one of its own from the text that it
//! was given, and trusts nobody before it.
//!
//! Terminal makes a pair of connected sockets as it starts the shell, and the
//! shell gets one end (`nukesh --lines-from`). Each message ([`ToShell`],
//! [`ToTerminal`]) is one line of JSON, which [`encode`] writes and [`Reader`]
//! reads. Neither side waits for the other. What is no message of these ends
//! the connection, and the shell goes on without it.
//!
//! Without the standard library, as the window server's checks are to run
//! wherever they are needed.

#![forbid(unsafe_code)]
#![no_std]

extern crate alloc;

mod messages;
#[cfg(test)]
mod tests;

use alloc::borrow::ToOwned;
use alloc::string::String;
use core::fmt;

use manifest::unseen;
/// Whether a text, such as the path that goes with a line, holds what a person
/// would not see in it.
pub use manifest::unseen::hides_characters;

pub use messages::{Broken, MESSAGE_MOST, Reader, ToShell, ToTerminal, Why, encode};

/// The most bytes of a line. A command that somebody can read before they
/// run it is far shorter.
pub const LINE_MOST: usize = 4096;

/// The most bytes of the name of who put a line there, as shown: it stands
/// in one row with the words around it.
pub const NAME_MOST: usize = 64;

/// More spaces in a row than a line may have: they could push what follows
/// out of sight.
const GAP: &str = "   ";

/// Why a text is not put at the prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// There is no text.
    Empty,
    /// It is longer than [`LINE_MOST`].
    TooLong,
    /// It holds the end of a line, which would run what stands before it.
    Ends,
    /// It holds a character that is not seen: a control character, one of no
    /// width or one that turns the direction of the text.
    Hidden,
    /// It starts or ends with a space, has more than two in a row, or holds a
    /// blank that is no space. One at the start can keep a command out of the
    /// history, and another blank looks as if it parted two words.
    Spaces,
    /// It holds a reference to the history (`!!`, `^old^new`), for which the
    /// shell would put in text that is not shown.
    History,
    /// It is no whole command, such as one with an open quote. Only the shell
    /// can tell.
    Unfinished,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Refused::Empty => "the line is empty",
            Refused::TooLong => "the line is too long",
            Refused::Ends => "the text has more than one line",
            Refused::Hidden => "the line holds characters that are not seen",
            Refused::Spaces => "the line holds spaces that could hide a part of it",
            Refused::History => "the line refers to the shell's history",
            Refused::Unfinished => "the line is no whole command",
        })
    }
}

impl core::error::Error for Refused {}

/// A line that may be put at the prompt: one that is seen whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line(String);

impl Line {
    /// The line `text`.
    ///
    /// # Errors
    ///
    /// What of it would not be seen, or would not be what runs.
    pub fn new(text: &str) -> Result<Line, Refused> {
        if text.is_empty() {
            return Err(Refused::Empty);
        }
        if text.len() > LINE_MOST {
            return Err(Refused::TooLong);
        }
        if text.contains(ends_a_line) {
            return Err(Refused::Ends);
        }
        if unseen::hides_characters(text) || marks_ascii(text) {
            return Err(Refused::Hidden);
        }
        if hides_in_blanks(text) {
            return Err(Refused::Spaces);
        }
        if refers_to_history(text) {
            return Err(Refused::History);
        }
        Ok(Line(text.to_owned()))
    }

    /// Its text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The name of who put a line there, as it is shown between quotes: `name`
/// without what is not seen of it and without quotes of its own, and not longer
/// than [`NAME_MOST`]. A name of which nothing is left is none.
#[must_use]
pub fn shown_name(name: &str) -> Option<String> {
    let mut shown = unseen::seen(name);
    shown.retain(|c| !matches!(c, '"' | '“' | '”' | '„' | '‟'));
    let mut shown = shown.trim().to_owned();
    shown.truncate(shown.floor_char_boundary(NAME_MOST));
    (!shown.is_empty()).then_some(shown)
}

/// Whether `c` ends a line for a shell, a terminal or a reader of text.
fn ends_a_line(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// Whether a character without a picture of its own follows an ASCII one. One
/// may say how a digit, a `#` or a `*` is drawn, and the shell reads `*` with it
/// as other than the `*` that is seen.
fn marks_ascii(text: &str) -> bool {
    let mut pairs = text.chars().zip(text.chars().skip(1));
    pairs.any(|(c, next)| c.is_ascii() && !unseen::shown_as_is(next))
}

/// Whether blanks of `text` could hide a part of it, or are none for the shell.
fn hides_in_blanks(text: &str) -> bool {
    text.starts_with(' ')
        || text.ends_with(' ')
        || text.contains(GAP)
        || text.contains(|c: char| c.is_whitespace() && c != ' ')
}

/// Whether the shell could put text from its history in the place of some of
/// `text`. An exclamation mark is a mark alone within single quotes, at the
/// end of a word, and before `=` or `(`. What is in doubt counts as a
/// reference: the shell looks once more, as it is set.
fn refers_to_history(text: &str) -> bool {
    let (mut single, mut double) = (false, false);
    let mut characters = text.chars().peekable();
    while let Some(c) = characters.next() {
        match c {
            '\'' if !double => single = !single,
            '"' if !single => double = !double,
            '!' if !single => match characters.peek() {
                None | Some(' ' | '=' | '(') => {}
                Some('"') if double => {}
                Some(_) => return true,
            },
            // A backslash takes the meaning from a quote, and not from an
            // exclamation mark: the shell takes that backslash away.
            '\\' if !single => {
                characters.next_if(|next| *next != '!');
            }
            _ => {}
        }
    }
    text.starts_with('^')
}
