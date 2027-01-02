// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text as its lines, each with its end. Everything in this crate that
//! counts lines counts these: a line ends after `\n`, and the last one may
//! have no end.

use std::io::BufRead as _;
use std::ops::Range;

/// The most lines a text is split into. What is left of a longer one counts
/// as part of its last line, so that a line's number always fits.
const LINES_MAX: usize = i32::MAX as usize - 1;

/// What some programs put at the start of a text to say that it is UTF-8. It
/// belongs to no line, and below another one nothing reads it.
pub(crate) const UTF8_MARK: &[u8] = b"\xef\xbb\xbf";

/// The lines of a text, found once and then looked up by number.
#[derive(Clone, Debug)]
pub struct Lines<'a> {
    text: &'a [u8],
    ends: Vec<usize>,
}

impl<'a> Lines<'a> {
    /// Finds the lines of `text`. An empty text has none.
    #[must_use]
    pub fn new(text: &'a [u8]) -> Self {
        Self { text, ends: line_ends(text) }
    }

    /// How many lines there are.
    #[must_use]
    pub fn len(&self) -> u32 {
        count(&self.ends)
    }

    /// Whether the text is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    /// Line `number`, counted from 0, with its end.
    ///
    /// # Panics
    ///
    /// If the text has no such line.
    #[must_use]
    pub fn line(&self, number: u32) -> &'a [u8] {
        self.text(number..number + 1)
    }

    /// The bytes of a range of lines.
    ///
    /// # Panics
    ///
    /// If the text has no such lines.
    #[must_use]
    pub fn text(&self, lines: Range<u32>) -> &'a [u8] {
        &self.text[bytes(&self.ends, &lines)]
    }

    /// The lines of a range, one by one.
    pub(crate) fn iter(&self, lines: Range<u32>) -> impl ExactSizeIterator<Item = &'a [u8]> + '_ {
        lines.map(|number| self.line(number))
    }
}

/// Where each line of `text` ends, its `\n` included.
pub(crate) fn line_ends(text: &[u8]) -> Vec<usize> {
    let (mut ends, mut left, mut end) = (Vec::new(), text, 0);
    // The standard library looks for the end of a line many bytes at once.
    // Reading what is in memory never fails.
    while let Ok(read @ 1..) = left.skip_until(b'\n') {
        end += read;
        if ends.len() == LINES_MAX {
            ends.pop();
            end = text.len();
            left = &[];
        }
        ends.push(end);
    }
    ends
}

/// The number of lines behind `ends`, which [`LINES_MAX`] holds in range.
pub(crate) fn count(ends: &[usize]) -> u32 {
    ends.len() as u32
}

/// The bytes that a range of lines takes.
pub(crate) fn bytes(ends: &[usize], lines: &Range<u32>) -> Range<usize> {
    let start = |line: u32| if line == 0 { 0 } else { ends[line as usize - 1] };
    start(lines.start)..start(lines.end)
}

/// A line's end: `\r\n`, `\n`, or nothing for a last line without one.
pub(crate) fn end_of(line: &[u8]) -> &[u8] {
    if line.ends_with(b"\r\n") {
        b"\r\n"
    } else if line.ends_with(b"\n") {
        b"\n"
    } else {
        b""
    }
}

/// A line without its end.
pub(crate) fn without_end(line: &[u8]) -> &[u8] {
    &line[..line.len() - end_of(line).len()]
}

/// Whether a byte is a space as Git counts them: a space, a tab, or a part of
/// a line's end.
pub(crate) fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

/// The spaces and tabs a line starts with.
pub(crate) fn indent_of(line: &[u8]) -> &[u8] {
    let length = line.iter().take_while(|byte| matches!(byte, b' ' | b'\t')).count();
    &line[..length]
}

/// Whether a line holds only spaces.
pub(crate) fn is_blank(line: &[u8]) -> bool {
    line.iter().all(|byte| is_space(*byte))
}

/// Whether a line holds a letter or a digit, and not signs alone.
pub(crate) fn has_letters(line: &[u8]) -> bool {
    line.iter().any(|byte| byte.is_ascii_alphanumeric() || !byte.is_ascii())
}
