// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The text of a document as a reader writes it: as much as was asked for,
//! without what is no letter, and what its parts are.

use file_work::inside::{Colored, PARTS_MAX, Part, What};

/// The text of a document as it is gathered, line after line.
#[derive(Debug)]
pub struct Page {
    text: String,
    parts: Vec<Part>,
    lines: usize,
    lines_most: usize,
    bytes_most: usize,
    /// Whether something did not fit.
    full: bool,
}

impl Page {
    /// An empty one that takes `lines_most` lines and `bytes_most` bytes.
    pub fn new(lines_most: usize, bytes_most: usize) -> Page {
        Page {
            text: String::new(),
            parts: Vec::new(),
            lines: 0,
            lines_most,
            bytes_most,
            full: false,
        }
    }

    /// Whether nothing more fits, so that reading can stop.
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Adds `words`, which are `what`, without what is no letter.
    pub fn push(&mut self, words: &str, what: Option<What>) {
        let start = self.text.len();
        for letter in words.chars() {
            let letter = if letter == '\n' { ' ' } else { letter };
            if letter.is_control() && letter != '\t' {
                continue;
            }
            if self.lines >= self.lines_most
                || self.text.len() + letter.len_utf8() > self.bytes_most
            {
                self.full = true;
                break;
            }
            self.text.push(letter);
        }
        // The text is no longer than `u32` counts.
        let (Some(what), Ok(start), Ok(end)) =
            (what, u32::try_from(start), u32::try_from(self.text.len()))
        else {
            return;
        };
        match self.parts.last_mut() {
            Some(last) if last.end == start && last.what == what => last.end = end,
            _ if start < end => self.parts.push(Part { start, end, what }),
            _ => {}
        }
    }

    /// Adds a tab, between the cells of a row.
    pub fn tab(&mut self) {
        self.push("\t", None);
    }

    /// Ends the line, if it has anything.
    pub fn end_line(&mut self) {
        if !self.is_at_line_start() {
            self.new_line();
        }
    }

    /// Ends the line, with or without anything on it.
    pub fn new_line(&mut self) {
        if self.lines < self.lines_most.saturating_sub(1) && self.text.len() < self.bytes_most {
            self.text.push('\n');
            self.lines += 1;
        } else {
            // Whatever follows has no line.
            self.lines = self.lines_most;
        }
    }

    /// Whether the next words are the first of their line.
    pub fn is_at_line_start(&self) -> bool {
        self.text.is_empty() || self.text.ends_with('\n')
    }

    /// Adds room between two words, once.
    pub fn room(&mut self) {
        if !self.is_at_line_start() && !self.text.ends_with(' ') {
            self.push(" ", None);
        }
    }

    /// Leaves a line empty, if anything stands before it.
    pub fn blank_line(&mut self) {
        self.end_line();
        if !self.text.is_empty() && !self.text.ends_with("\n\n") {
            self.new_line();
        }
    }

    /// The text for a preview, if there is any.
    pub fn colored(self) -> Option<Colored> {
        let Page { mut text, mut parts, full, .. } = self;
        text.truncate(text.trim_end_matches('\n').len());
        parts.retain(|part| part.end as usize <= text.len());
        parts.truncate(PARTS_MAX);
        (!text.is_empty()).then_some(Colored { text, parts, code: false, more: full })
    }

    /// The text alone, and whether there was more.
    pub fn words(self) -> (String, bool) {
        (self.text, self.full)
    }
}
