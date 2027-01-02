// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the layouts of a text know of a paragraph they measured, which
//! may be cut in parts, and which paragraphs the control hides. When a
//! part of a very long line stands in the wrong place, look at
//! [`Lengths`]; when a line after a fold does, at [`Hidden`].

use std::ops::Range;
use std::sync::Arc;

use dukui_render::geometry::Size;

use crate::Laid;
use crate::edit::{Source, graphemes, signed};

/// The bytes past which a paragraph is laid out in parts: some hundred
/// lines of code, the most that is shaped again in one key without the
/// person seeing it.
pub(super) const LONG: usize = 10_000;

/// The bytes of one part: more than a window across, or some lines down. A
/// key shapes one again, so that a longer part would be felt in each key,
/// and a shorter one cuts words of scripts that join their letters more
/// often.
pub(super) const PART: usize = 1_024;

/// How far before a part's end a better place to cut is looked for: the
/// start of a word, or else the edge of a character.
const CUT_LOOK: usize = 64;

/// A paragraph measured: where it is, its size, and the layouts of its parts
/// while they are kept. A paragraph that is not cut has one part.
#[derive(Clone, Debug)]
pub(super) struct Known {
    /// Its bytes, without its line break.
    pub(super) range: Range<usize>,
    /// Which paragraph of the text it is, counted from 0.
    pub(super) index: usize,
    /// The size of all of it, the parts not laid out yet at what they are
    /// taken to be.
    pub(super) size: Size,
    /// The parts measured, in order.
    pub(super) parts: Vec<Part>,
}

/// A part of a paragraph, measured.
#[derive(Clone, Debug)]
pub(super) struct Part {
    pub(super) number: usize,
    pub(super) size: Size,
    pub(super) laid: Option<Arc<Laid>>,
    pub(super) used: u64,
}

/// How many parts a paragraph of `len` bytes that is cut has.
pub(super) fn parts_in(len: usize) -> usize {
    len.div_ceil(PART).max(1)
}

/// Where part `number` of `paragraph` starts. Where it is depends only on
/// the text beside it, so the parts before an edit stay as they are.
pub(super) fn cut(source: &dyn Source, paragraph: &Range<usize>, number: usize) -> usize {
    let at = paragraph.start + number * PART;
    if number == 0 || at >= paragraph.end {
        return at.clamp(paragraph.start, paragraph.end);
    }
    let from = source.floor_char(at - CUT_LOOK);
    let text = source.slice(from..source.floor_char(at));
    let bytes = text.as_bytes();
    let word = (1..bytes.len())
        .rev()
        .find(|&at| bytes[at - 1] == b' ' && bytes[at].is_ascii_alphanumeric());
    let edge = || {
        let edges = graphemes(&text);
        // The last edge is the end of what was read, which may be inside a
        // character; the one before is a character's.
        edges[edges.len().saturating_sub(2)]
    };
    from + word.unwrap_or_else(edge)
}

/// Which part of `paragraph` holds `offset`, and its bytes: the part that
/// ends there rather than the one that starts there, when `ending`.
pub(super) fn part_at(
    source: &dyn Source,
    paragraph: &Range<usize>,
    offset: usize,
    ending: bool,
) -> usize {
    let last = parts_in(paragraph.len()) - 1;
    let mut number = ((offset - paragraph.start) / PART).min(last);
    while number < last && cut(source, paragraph, number + 1) <= offset {
        number += 1;
    }
    if ending && number > 0 && cut(source, paragraph, number) == offset {
        number -= 1;
    }
    number
}

/// The first part of a paragraph from `start` that a change at `at` may have
/// touched: those before it are cut and laid out as they were.
pub(super) fn first_touched(start: usize, at: usize) -> usize {
    (at - start) / PART
}

/// The lengths of a paragraph's parts along the way they follow one
/// another: down where the text wraps, and across where it does not.
pub(super) struct Lengths<'a> {
    pub(super) parts: &'a [Part],
    /// How many parts there are.
    pub(super) count: usize,
    /// What a part not laid out is taken to be, and the last part.
    pub(super) usual: f64,
    pub(super) last: f64,
    /// Whether they follow one another down.
    pub(super) down: bool,
}

impl Lengths<'_> {
    fn of(&self, part: &Part) -> f64 {
        if self.down { part.size.height } else { part.size.width }
    }

    /// The parts before `number`, together.
    pub(super) fn before(&self, number: usize) -> f64 {
        let taken = |number: usize| {
            if number == self.count {
                (number - 1) as f64 * self.usual + self.last
            } else {
                number as f64 * self.usual
            }
        };
        let known = self.parts.iter().take_while(|part| part.number < number);
        known.fold(taken(number), |sum, part| {
            let taken = if part.number + 1 == self.count { self.last } else { self.usual };
            sum + self.of(part) - taken
        })
    }

    /// The part `at` along the way: the first before them all, the last
    /// after.
    pub(super) fn at(&self, at: f64) -> usize {
        let (mut from, mut number) = (0.0, 0);
        let among = |from: f64| {
            // Saturates for a place past the last part, which is clamped.
            ((at - from).max(0.0) / self.usual.max(1.0)) as usize
        };
        for part in self.parts {
            let gap = part.number - number;
            let start = from + gap as f64 * self.usual;
            if at < start {
                return (number + among(from)).min(part.number.saturating_sub(1));
            }
            from = start + self.of(part);
            if at < from {
                return part.number;
            }
            number = part.number + 1;
        }
        (number + among(from)).min(self.count - 1)
    }
}

/// The paragraphs the control hides, which have no height.
#[derive(Debug, Default)]
pub(super) struct Hidden {
    /// The paragraphs, counted from 0, in order and apart; the first
    /// paragraph is never one.
    ranges: Vec<Range<usize>>,
    /// For each of `ranges` and past the last, how many the ones before it
    /// hide together.
    before: Vec<usize>,
}

impl Hidden {
    pub(super) fn new(ranges: Vec<Range<usize>>) -> Hidden {
        debug_assert!(
            ranges.first().is_none_or(|first| first.start > 0)
                && ranges.windows(2).all(|two| two[0].end < two[1].start),
            "the paragraphs hidden are out of order or meet, or hide the first"
        );
        let mut before = Vec::with_capacity(ranges.len() + 1);
        let mut sum = 0;
        before.push(0);
        before.extend(ranges.iter().map(|range| {
            sum += range.len();
            sum
        }));
        Hidden { ranges, before }
    }

    pub(super) fn ranges(&self) -> &[Range<usize>] {
        &self.ranges
    }

    /// The paragraphs hidden together with `index`, if it is hidden.
    pub(super) fn around(&self, index: usize) -> Option<Range<usize>> {
        let at = self.ranges.partition_point(|range| range.end <= index);
        self.ranges.get(at).filter(|range| range.contains(&index)).cloned()
    }

    /// How many paragraphs that show come before `index`.
    pub(super) fn shown_before(&self, index: usize) -> usize {
        if self.ranges.is_empty() {
            return index;
        }
        let at = self.ranges.partition_point(|range| range.end <= index);
        let into = self.ranges.get(at).map_or(0, |range| index.saturating_sub(range.start));
        index - self.before[at] - into
    }

    /// The paragraph that `shown` paragraphs that show come before.
    pub(super) fn index_of(&self, shown: usize) -> usize {
        if self.ranges.is_empty() {
            return shown;
        }
        let (mut low, mut high) = (0, self.ranges.len());
        while low < high {
            let middle = low + (high - low) / 2;
            if self.ranges[middle].start - self.before[middle] <= shown {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        shown + self.before[low]
    }
}

/// The room that the control leaves above paragraphs for what it draws.
#[derive(Debug, Default)]
pub(super) struct Rooms {
    /// The paragraphs, counted from 0, in order; one with two rooms is there
    /// twice.
    pub(super) above: Vec<usize>,
    pub(super) high: f64,
}

impl Rooms {
    /// How high the rooms down to paragraph `index` are together, with its own.
    pub(super) fn above(&self, index: usize) -> f64 {
        self.above.partition_point(|paragraph| *paragraph <= index) as f64 * self.high
    }
}

/// How far what follows `change` moves.
pub(super) fn moved_by(change: &crate::edit::Change) -> isize {
    signed(change.text.len()) - signed(change.range.len())
}
