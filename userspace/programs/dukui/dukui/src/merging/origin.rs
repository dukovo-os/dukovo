// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who the lines and words of the result come from.
//!
//! It is read off the text itself and not off the answer, so it is right
//! whatever the person typed: a word that was not there before, and that a
//! side has in its line, came from that side. Each line is held against the
//! line it is most like in each of the three texts, in its region alone. What
//! is found is kept with the region until its text changes.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

use text_compare::{Change, ChangedWords, Lines, changed_words, pairs};

use super::{MergeDraft, Side};

/// Who a part of the result comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    /// The one side.
    One,
    /// The other side.
    Other,
    /// Both sides.
    Both,
    /// The person, who typed it.
    Typed,
}

impl Origin {
    /// Where something comes from that is from here and from there.
    fn and(self, other: Origin) -> Origin {
        match (self, other) {
            (one, other) if one == other => one,
            // What a person put between words of a side leaves the line that
            // side's.
            (Origin::Typed, side) | (side, Origin::Typed) => side,
            _ => Origin::Both,
        }
    }
}

/// Who a line of the result comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResultLine {
    /// Who it is from as a whole; none where it is as it was before.
    pub origin: Option<Origin>,
    /// The words that were not there before, in bytes from the line's start,
    /// with who they are from. In a line of which nothing was there, only those
    /// that are not from its `origin`.
    pub words: Vec<(Range<usize>, Origin)>,
}

/// The most lines of a region that are held against one another to find which
/// became which. Every letter typed in a place asks for it anew, and in one of
/// tens of thousands of lines it would be felt. There, a line that a side does
/// not have as it is counts as none of that side's.
const PAIRED_MAX: usize = 2_000;

/// The lines of a region.
#[derive(Debug)]
pub(super) struct MadeLines {
    lines: Vec<MadeLine>,
}

#[derive(Debug)]
struct MadeLine {
    /// Where it starts and ends in the region's text, without its break.
    range: Range<usize>,
    /// The line that it is most like of the text before, of the one side and of
    /// the other, each counted from the region's first.
    like: [Option<u32>; 3],
    /// Who it comes from, once it was in view.
    from: OnceLock<ResultLine>,
}

/// The texts in the order of [`MadeLine::like`].
const TEXTS: [Side; 3] = [Side::Base, Side::One, Side::Other];

impl MergeDraft {
    /// Who a line of the result comes from, counted from 0 as the lines of
    /// [`text_so_far`](MergeDraft::text_so_far).
    #[must_use]
    pub fn line(&self, line: usize) -> ResultLine {
        self.line_in(self.text_so_far().paragraph(self.text_so_far().line_start(line)))
    }

    /// Who the line with the bytes `bytes` of the result comes from. It may be
    /// put together of two regions, where the person joined their lines.
    pub(crate) fn line_in(&self, bytes: Range<usize>) -> ResultLine {
        let mut whole = ResultLine::default();
        for region in self.region_at(bytes.start)..self.parts.len() {
            let of = self.bytes(region);
            if of.start > bytes.end || (of.start == bytes.end && !bytes.is_empty()) {
                break;
            }
            let made = self.part(region).made.get_or_init(|| self.make_lines(region));
            let first = made.lines.partition_point(|line| of.start + line.range.end < bytes.start);
            let lines = made.lines[first..].iter();
            for made in lines.take_while(|line| of.start + line.range.start <= bytes.end) {
                let (range, line) = (&made.range, self.origin_of(region, made));
                let Some(origin) = line.origin else { continue };
                whole.origin = Some(whole.origin.map_or(origin, |before| before.and(origin)));
                let shift = (of.start + range.start) as isize - bytes.start as isize;
                let moved = |at: usize| at.saturating_add_signed(shift).min(bytes.len());
                let is_part = line.words.is_empty() && range.len() < bytes.len();
                let all = is_part.then(|| (0..range.len(), origin));
                let words = line.words.iter().cloned().chain(all);
                whole
                    .words
                    .extend(words.map(|(word, from)| (moved(word.start)..moved(word.end), from)));
            }
        }
        whole
    }

    fn make_lines(&self, region: usize) -> MadeLines {
        let text = self.result.slice(self.bytes(region));
        #[cfg(test)]
        super::WORKED.set(super::WORKED.get() + text.len());
        let lines: Vec<&str> = text.split_inclusive('\n').map(without_break).collect();
        let of = &self.regions()[region].lines;
        let like = TEXTS.map(|side| {
            let side = String::from_utf8_lossy(self.merge.lines(side, of.of(side)));
            partners(&text, &lines, &side)
        });
        let mut next = 0;
        let starts = text.split_inclusive('\n').map(|line| {
            let start = next;
            next += line.len();
            start
        });
        let made = starts.zip(&lines).enumerate().map(|(at, (start, line))| MadeLine {
            range: start..start + line.len(),
            like: like.each_ref().map(|side| side[at]),
            from: OnceLock::new(),
        });
        MadeLines { lines: made.collect() }
    }

    /// Who a line of a region comes from.
    fn origin_of<'a>(&self, region: usize, line: &'a MadeLine) -> &'a ResultLine {
        line.from.get_or_init(|| {
            let start = self.bytes(region).start;
            let text = self.result.slice(start + line.range.start..start + line.range.end);
            let lines = &self.regions()[region].lines;
            let fresh = std::array::from_fn(|at| {
                let side = TEXTS[at];
                let first = lines.of(side).start;
                let like = line.like[at]
                    .map(|like| self.merge.lines(side, first + like..first + like + 1));
                let like = like.map(String::from_utf8_lossy);
                fresh_in(like.as_deref().map(without_break), &text)
            });
            made_line(&text, &fresh)
        })
    }
}

/// The line of `side`, by its number, that each line of `text` is or is most
/// like.
fn partners(text: &str, lines: &[&str], side: &str) -> Vec<Option<u32>> {
    let of_side: Vec<&str> = side.split_inclusive('\n').map(without_break).collect();
    let mut found: Vec<Option<u32>> = vec![None; lines.len()];
    // Most of a long region that was typed in is as it was.
    let same = |pair: &(&&str, &&str)| pair.0 == pair.1;
    let above = lines.iter().zip(&of_side).take_while(same).count();
    let most = lines.len().min(of_side.len()) - above;
    let below = lines.iter().rev().zip(of_side.iter().rev()).take(most).take_while(same).count();
    let (end, side_end) = (lines.len() - below, of_side.len() - below);
    let as_it_was = (0..above).zip(0..).chain((end..lines.len()).zip(side_end..));
    for (line, other) in as_it_was {
        found[line] = Some(other as u32);
    }
    // How many lines are left that read so, and the first of them.
    let mut left: HashMap<&str, (usize, usize)> = HashMap::new();
    for (at, line) in of_side.iter().enumerate().take(side_end).skip(above) {
        left.entry(line).or_insert((0, at)).0 += 1;
    }
    let mut changed = false;
    for at in above..end {
        match left.get_mut(lines[at]) {
            Some((count, first)) if *count > 0 => {
                *count -= 1;
                found[at] = Some(*first as u32);
            }
            _ => changed = true,
        }
    }
    if changed && above < side_end && end.max(side_end) - above <= PAIRED_MAX {
        let (old, new) = (Lines::new(side.as_bytes()), Lines::new(text.as_bytes()));
        let change = Change { old: above as u32..side_end as u32, new: above as u32..end as u32 };
        for (like, line) in pairs(&change, &old, &new) {
            found[line as usize].get_or_insert(like);
        }
    }
    found
}

/// The bytes of `line` that are not in `before`: all of them without one.
fn fresh_in(before: Option<&str>, line: &str) -> Vec<Range<usize>> {
    match before {
        Some(before) if before == line => Vec::new(),
        Some(before) => match changed_words(before, line) {
            ChangedWords::Some { new, .. } => new,
            ChangedWords::All => std::iter::once(0..line.len()).collect(),
        },
        None => std::iter::once(0..line.len()).collect(),
    }
}

/// Who a line is from, by what in it was not there before, is not in the one
/// side's line, and not in the other's.
fn made_line(line: &str, fresh: &[Vec<Range<usize>>; 3]) -> ResultLine {
    let [before, one, other] = fresh;
    let mut cuts: Vec<usize> =
        fresh.iter().flatten().flat_map(|range| [range.start, range.end]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut words: Vec<(Range<usize>, Origin)> = Vec::new();
    for cut in cuts.windows(2) {
        let word = cut[0]..cut[1];
        let in_any = |ranges: &[Range<usize>]| {
            ranges.iter().any(|range| range.start <= word.start && word.end <= range.end)
        };
        if !in_any(before) {
            continue;
        }
        let from = match (in_any(one), in_any(other)) {
            (false, false) => Origin::Both,
            (false, true) => Origin::One,
            (true, false) => Origin::Other,
            (true, true) => Origin::Typed,
        };
        match words.last_mut() {
            Some((last, of)) if last.end == word.start && *of == from => last.end = word.end,
            _ => words.push((word, from)),
        }
    }
    // A line of spaces that came has no byte to tell by.
    if line.is_empty() && !before.is_empty() {
        let origin = match (one.is_empty(), other.is_empty()) {
            (true, true) => Origin::Both,
            (true, false) => Origin::One,
            (false, true) => Origin::Other,
            (false, false) => Origin::Typed,
        };
        return ResultLine { origin: Some(origin), words: Vec::new() };
    }
    let origin = words.iter().map(|(_, from)| *from).reduce(Origin::and);
    let joined = words.windows(2).all(|pair| pair[0].0.end == pair[1].0.start);
    let ends = words.first().zip(words.last()).map(|(first, last)| first.0.start..last.0.end);
    if joined && ends == Some(0..line.len()) {
        words.retain(|(_, from)| Some(*from) != origin);
    }
    ResultLine { origin, words }
}

fn without_break(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}
