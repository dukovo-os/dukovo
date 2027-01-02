// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The text of one version in one piece, with the place of each line.
//!
//! A line ends at `\n`, and a text that ends in one has no empty line after
//! it. A document breaks its lines at other signs too, and has that empty
//! line, so the lines here are not a document's.

use std::borrow::Cow;
use std::ops::Range;

use dukui_text::edit::Source;

use crate::document::TextDocument;

/// How a line ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineBreak {
    /// With `\n`.
    Feed,
    /// With `\r\n`.
    ReturnFeed,
    /// With the text.
    None,
}

impl LineBreak {
    fn bytes(self) -> usize {
        match self {
            LineBreak::Feed => 1,
            LineBreak::ReturnFeed => 2,
            LineBreak::None => 0,
        }
    }
}

/// The text of one version.
pub(crate) struct SideText {
    text: String,
    /// Where each line ends, its break included.
    ends: Vec<usize>,
    /// The document's revision, which the colors given for it name too.
    revision: u64,
}

impl SideText {
    pub(super) fn of(document: &TextDocument) -> SideText {
        let mut text = String::with_capacity(document.len());
        text.extend(document.chunks());
        let mut ends: Vec<usize> = (text.bytes().enumerate())
            .filter(|(_, byte)| *byte == b'\n')
            .map(|(at, _)| at + 1)
            .collect();
        if ends.last().copied().unwrap_or(0) < text.len() {
            ends.push(text.len());
        }
        SideText { text, ends, revision: document.revision() }
    }

    pub(super) fn bytes(&self) -> &[u8] {
        self.text.as_bytes()
    }

    /// The bytes of some lines, with their ends.
    pub(super) fn bytes_of(&self, lines: Range<usize>) -> &[u8] {
        &self.text.as_bytes()[self.start(lines.start)..self.start(lines.end)]
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// How many lines there are.
    pub(crate) fn lines(&self) -> usize {
        self.ends.len()
    }

    /// Where line `n` starts, or the text ends for the line past the last.
    pub(crate) fn start(&self, n: usize) -> usize {
        if n == 0 { 0 } else { self.ends[n - 1] }
    }

    /// How line `n` ends.
    pub(crate) fn break_of(&self, n: usize) -> LineBreak {
        let line = &self.text.as_bytes()[self.start(n)..self.ends[n]];
        match line {
            [.., b'\r', b'\n'] => LineBreak::ReturnFeed,
            [.., b'\n'] => LineBreak::Feed,
            _ => LineBreak::None,
        }
    }

    /// The bytes of line `n`, without its break.
    pub(crate) fn range(&self, n: usize) -> Range<usize> {
        self.start(n)..self.ends[n] - self.break_of(n).bytes()
    }

    /// Line `n`, without its break.
    pub(crate) fn line(&self, n: usize) -> &str {
        &self.text[self.range(n)]
    }

    /// Line `n` with its break.
    pub(crate) fn with_break(&self, n: usize) -> &str {
        &self.text[self.start(n)..self.ends[n]]
    }

    /// The line that holds `offset`; the last for one past it.
    pub(crate) fn line_at(&self, offset: usize) -> usize {
        self.ends.partition_point(|end| *end <= offset).min(self.ends.len().saturating_sub(1))
    }

    /// The text of `range`, and the last line's break with it when the range
    /// reaches the end of that line: what a person copies who chose all.
    pub(crate) fn copied(&self, range: Range<usize>) -> &str {
        let all = range.end == self.len() && range.start == 0;
        &self.text[if all { 0..self.text.len() } else { range }]
    }
}

impl PartialEq for SideText {
    fn eq(&self, other: &SideText) -> bool {
        self.revision == other.revision || self.text == other.text
    }
}

/// The text that an editor of it moves through, which ends before the last
/// line's break: after that there is no line to stand in.
impl Source for SideText {
    fn len(&self) -> usize {
        match self.lines() {
            0 => 0,
            lines => self.range(lines - 1).end,
        }
    }

    fn paragraph(&self, offset: usize) -> Range<usize> {
        if self.lines() == 0 { 0..0 } else { self.range(self.line_at(offset)) }
    }

    fn slice(&self, range: Range<usize>) -> Cow<'_, str> {
        Cow::Borrowed(&self.text[range])
    }

    fn break_at(&self, at: usize) -> usize {
        if at >= self.len() { 0 } else { self.ends[self.line_at(at)] - at }
    }

    fn break_before(&self, at: usize) -> usize {
        match self.line_at(at) {
            0 => 0,
            line => self.break_of(line - 1).bytes(),
        }
    }

    fn floor_char(&self, offset: usize) -> usize {
        self.text.floor_char_boundary(offset.min(self.len()))
    }

    fn paragraph_index(&self, offset: usize) -> usize {
        self.line_at(offset)
    }

    fn paragraph_start(&self, index: usize) -> Option<usize> {
        (index < self.lines().max(1)).then(|| self.start(index))
    }
}
