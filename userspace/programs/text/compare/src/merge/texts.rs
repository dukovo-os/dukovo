// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The three texts of a merge, split into lines once.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::OnceLock;

use super::{Ranges, Side, doubt};
use crate::lines::{self, UTF8_MARK, end_of};

/// A text that its merge holds.
#[derive(Debug)]
pub(super) struct Text {
    bytes: Vec<u8>,
    ends: Vec<usize>,
}

impl Text {
    fn new(bytes: Vec<u8>) -> Self {
        Self { ends: lines::line_ends(&bytes), bytes }
    }

    pub fn all(&self) -> &[u8] {
        &self.bytes
    }

    pub fn has_mark(&self) -> bool {
        self.bytes.starts_with(UTF8_MARK)
    }

    pub fn len(&self) -> u32 {
        lines::count(&self.ends)
    }

    /// The bytes that lines take in the text.
    pub fn bytes(&self, lines: &Range<u32>) -> Range<usize> {
        lines::bytes(&self.ends, lines)
    }

    pub fn text(&self, lines: Range<u32>) -> &[u8] {
        &self.bytes[self.bytes(&lines)]
    }

    pub fn line(&self, line: u32) -> &[u8] {
        self.text(line..line + 1)
    }

    pub fn iter(&self, lines: Range<u32>) -> impl ExactSizeIterator<Item = &[u8]> {
        lines.map(|line| self.line(line))
    }
}

#[derive(Debug)]
pub(super) struct Texts {
    base: Text,
    one: Text,
    other: Text,
    /// The end for a line that has none and gets one below it.
    pub line_end: &'static [u8],
    pub line_ends_settled: bool,
    pub mark_settled: bool,
    names_before: OnceLock<HashSet<u64>>,
}

/// How the lines of a text end.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ends {
    /// It has no line that ends.
    None,
    Alike(&'static [u8]),
    Mixed,
}

impl Texts {
    /// Holds the three texts. With `settle`, a side's change of every line's
    /// end is made in all three, and so is one of the mark of UTF-8.
    pub fn new(base: &[u8], one: &[u8], other: &[u8], settle: bool) -> Self {
        let ends = [base, one, other].map(ends_in);
        let changed = match ends {
            [Ends::Alike(before), Ends::Alike(one), Ends::Alike(other)] if settle => {
                [one, other].into_iter().find(|end| *end != before)
            }
            _ => None,
        };
        let mark = changed_mark([base, one, other]).filter(|_| settle);
        let held = |text: &[u8]| {
            let text = match changed {
                Some(end) => with_ends(text, end),
                None => text.to_vec(),
            };
            Text::new(match mark {
                Some(marked) => with_mark(text, marked),
                None => text,
            })
        };
        // Where the sides do not agree and no text before says more, neither
        // is asked first.
        let found = match ends {
            [Ends::Alike(end), ..] => Some(end),
            [_, Ends::Alike(one), Ends::Alike(other)] if one != other => None,
            [_, Ends::Alike(end), _] | [_, _, Ends::Alike(end)] => Some(end),
            _ => None,
        };
        Self {
            base: held(base),
            one: held(one),
            other: held(other),
            line_end: changed.or(found).unwrap_or(b"\n"),
            line_ends_settled: changed.is_some(),
            mark_settled: mark.is_some(),
            names_before: OnceLock::new(),
        }
    }

    /// The [`doubt::names`] in the text before, looked for once.
    pub fn names_before(&self) -> &HashSet<u64> {
        self.names_before.get_or_init(|| doubt::names(self.base.all()).collect())
    }

    pub fn of(&self, side: Side) -> &Text {
        match side {
            Side::Base => &self.base,
            Side::One => &self.one,
            Side::Other => &self.other,
        }
    }

    /// Whether the last line of what both sides' lines were joined to has an
    /// end: the side that changed this has its way. Nothing, where the lines
    /// are not the last ones of the text, which all have one.
    pub fn last_line_ends(&self, lines: &Ranges) -> Option<bool> {
        let at_end = |side: Side| lines.of(side).end == self.of(side).len();
        if !(at_end(Side::Base) && at_end(Side::One) && at_end(Side::Other)) {
            return None;
        }
        // An empty text has no last line that could lack an end.
        let ends = |side: Side| {
            let text = self.of(side).all();
            text.is_empty() || text.ends_with(b"\n")
        };
        let (base, one, other) = (ends(Side::Base), ends(Side::One), ends(Side::Other));
        Some(if one == base { other } else { one })
    }
}

/// Whether the merged text has the mark of UTF-8, where a side gave it one or
/// took it away. An empty text has no start that could lack it.
fn changed_mark(texts: [&[u8]; 3]) -> Option<bool> {
    let has = |text: &[u8]| (!text.is_empty()).then(|| text.starts_with(UTF8_MARK));
    let before = has(texts[0]).unwrap_or(false);
    [has(texts[1]), has(texts[2])].into_iter().flatten().find(|marked| *marked != before)
}

fn with_mark(text: Vec<u8>, marked: bool) -> Vec<u8> {
    match text.strip_prefix(UTF8_MARK) {
        Some(plain) if !marked => plain.to_vec(),
        None if marked && !text.is_empty() => [UTF8_MARK, &text].concat(),
        _ => text,
    }
}

fn ends_in(text: &[u8]) -> Ends {
    let mut ends = Ends::None;
    for line in text.split_inclusive(|byte| *byte == b'\n') {
        let end: &'static [u8] = match end_of(line) {
            b"" => continue,
            b"\n" => b"\n",
            _ => b"\r\n",
        };
        match ends {
            Ends::None => ends = Ends::Alike(end),
            Ends::Alike(before) if before == end => {}
            _ => return Ends::Mixed,
        }
    }
    ends
}

fn with_ends(text: &[u8], end: &[u8]) -> Vec<u8> {
    let mut changed = Vec::with_capacity(text.len());
    for line in text.split_inclusive(|byte| *byte == b'\n') {
        let old = end_of(line);
        changed.extend_from_slice(&line[..line.len() - old.len()]);
        changed.extend_from_slice(if old.is_empty() { old } else { end });
    }
    changed
}
