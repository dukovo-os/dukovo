// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From the question to the whole answer.

use std::io::{self, Write};

use file_inside::words::{Ask, Said, Words};
use file_inside::{Look, Pixels, Text};
use file_work::inside::{Answer, Name, Nothing};
use file_work::lines;
use file_work::said::Group;

use crate::given::Given;
use crate::kinds;

/// The answer to a question, ready to be written: nothing of it goes out
/// before all of it is there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Whole {
    /// The first line.
    pub said: Said,
    /// The bytes that follow it: pixels or words.
    pub bytes: Vec<u8>,
    /// The names that follow those.
    pub names: Vec<Name>,
}

impl From<Nothing> for Whole {
    fn from(why: Nothing) -> Whole {
        Whole::of(Answer::Nothing(why), Vec::new())
    }
}

impl Whole {
    fn of(answer: Answer, bytes: Vec<u8>) -> Whole {
        Whole { said: Said::Inside(answer), bytes, names: Vec::new() }
    }

    /// Writes all of it.
    ///
    /// # Errors
    ///
    /// When nobody reads it.
    pub fn write(self, mut to: impl Write) -> io::Result<()> {
        lines::write(&mut to, &self.said)?;
        to.write_all(&self.bytes)?;
        let size = |name: &Name| name.path.len() + 100;
        let mut groups = lines::grouped(self.names, size).into_iter().peekable();
        while let Some(rows) = groups.next() {
            let group = Group { rows, more: groups.peek().is_some() };
            lines::write(&mut to, &Said::Inside(Answer::Names(group)))?;
        }
        Ok(())
    }
}

/// Answers `ask` about the file `given`.
#[must_use]
pub fn answer(ask: &Ask, given: Given) -> Whole {
    let whole = match *ask {
        // It has no whole answer: `unpack` gives it thing by thing.
        Ask::Unpack(_) => Err(Nothing::Unknown),
        Ask::Picture { side } => kinds::picture(given, side)
            .map(|Pixels { picture, bytes }| Whole::of(Answer::Picture(picture), bytes)),
        Ask::Preview { side } => {
            kinds::preview(given, side).map(|Look { mut preview, pixels, names }| {
                // Whoever hears of things waits for their names.
                preview.holds.take_if(|holds| holds.things > 0 && names.is_empty());
                let answer = Answer::Preview(Box::new(preview));
                Whole { names, ..Whole::of(answer, pixels) }
            })
        }
        Ask::Words { most } => kinds::words(given, most).map(|Text { text, title, more }| Whole {
            said: Said::Words(Words { bytes: text.len(), title, more }),
            bytes: text.into_bytes(),
            names: Vec::new(),
        }),
    };
    whole.unwrap_or_else(Whole::from)
}
