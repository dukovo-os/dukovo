// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lines that both sides put into one place alike.
//!
//! They are taken once, and what is left of the place is smaller. That is
//! right only if the rest still makes sense by itself: two functions added at
//! one place may both end with `return 0;` and a brace, and without them
//! neither side's rest is a function. So a part is cut out only where the
//! lines beside it are whole (`is_whole`), or replace lines that were no more
//! whole than they are.
//!
//! Brackets and indents do not tell everything. In an entry of a table or of a
//! catalog of translations, every line stands at the edge, and two entries may
//! differ in the first line alone. So where both only added lines, a part is
//! cut out only at a blank line or between lines of one kind, such as two `use`
//! lines (`is_own`).

use std::ops::Range;

use super::texts::{Text, Texts};
use super::{Ranges, Side};
use crate::compare::{Change, exact_changes};
use crate::lines::{Lines, has_letters, indent_of, is_blank};
use crate::pairs::pairs;
use crate::words::{self, Kind};

/// Shared lines between two differences are a part of their own if there are
/// more than this many, as in Git's level `zealous`. A few shared lines
/// would only make two questions of one.
const BETWEEN_LEAST: u32 = 3;

/// The blank lines passed over to find what comes below: more part whatever
/// stands around them.
const BLANKS_MAX: u32 = 20;

/// The bytes read to tell what a line starts with.
const START_READ: usize = 256;

/// Lines of both sides: a difference, or shared ones.
pub(super) struct Part {
    pub shared: bool,
    pub one: Range<u32>,
    pub other: Range<u32>,
}

/// The lines of a place in both sides as differences and shared parts, which
/// have at least `between` lines where they stand between two differences.
pub(super) fn parts(texts: &Texts, place: &Ranges, between: u32) -> Vec<Part> {
    let one = texts.of(Side::One);
    let changes = between_the_sides(texts, place);
    let mut parts: Vec<Part> = Vec::new();
    let (mut one_at, mut other_at) = (place.one.start, place.other.start);
    for Change { old, new } in changes {
        let (one_end, other_end) = (place.one.start + old.end, place.other.start + new.end);
        let shared = one_at..place.one.start + old.start;
        let few =
            (shared.end - shared.start) < between || !one.iter(shared.clone()).any(has_letters);
        match parts.last_mut() {
            Some(last) if few => (last.one.end, last.other.end) = (one_end, other_end),
            _ => {
                let other_shared = other_at..place.other.start + new.start;
                if !shared.is_empty() {
                    parts.push(Part { shared: true, one: shared.clone(), other: other_shared });
                }
                parts.push(Part {
                    shared: false,
                    one: shared.end..one_end,
                    other: place.other.start + new.start..other_end,
                });
            }
        }
        (one_at, other_at) = (one_end, other_end);
    }
    if one_at < place.one.end {
        let (one, other) = (one_at..place.one.end, other_at..place.other.end);
        parts.push(Part { shared: true, one, other });
    }
    if place.base.is_empty() {
        close_blocks(texts, &mut parts);
        keep_blank_lines(texts, &mut parts);
        parts.retain(|part| !part.shared || !part.one.is_empty());
        parts.dedup_by(|below, above| {
            let differ = !above.shared && !below.shared;
            if differ {
                (above.one.end, above.other.end) = (below.one.end, below.other.end);
            }
            differ
        });
    }
    parts
}

/// Gives the end of a block to the difference that began it: the shared lines
/// below until its brackets are closed and no line is deeper than its first.
fn close_blocks(texts: &Texts, parts: &mut [Part]) {
    let one = texts.of(Side::One);
    for at in 1..parts.len() {
        let [.., part, below] = &mut parts[..=at] else { return };
        let mut open = depth(one.text(part.one.clone()));
        let first = one.iter(part.one.clone()).find(|line| !is_blank(line));
        let Some(first) = first.filter(|_| !part.shared) else { continue };
        let in_block = one.iter(below.one.clone()).take_while(|line| {
            let inside = open > 0 || is_blank(line) || is_deeper(line, first);
            open += depth(line);
            inside
        });
        let to_last = in_block.enumerate().filter(|(_, line)| !is_blank(line)).last();
        let count = to_last.map_or(0, |(last, _)| last as u32 + 1);
        (part.one.end, part.other.end) = (part.one.end + count, part.other.end + count);
        (below.one.start, below.other.start) = (below.one.start + count, below.other.start + count);
    }
}

/// Gives the blank lines at a cut to the difference beside it. They part it
/// from what comes next, and if both sides' lines are taken, each needs its
/// own.
fn keep_blank_lines(texts: &Texts, parts: &mut [Part]) {
    let blank = |line: u32| is_blank(texts.of(Side::One).line(line));
    for at in 0..parts.len() {
        if parts[at].shared {
            continue;
        }
        if let Some(below) = parts.get_mut(at + 1) {
            let count = below.one.clone().take_while(|line| blank(*line)).count() as u32;
            (below.one.start, below.other.start) =
                (below.one.start + count, below.other.start + count);
            (parts[at].one.end, parts[at].other.end) =
                (parts[at].one.end + count, parts[at].other.end + count);
            if count > 0 {
                continue;
            }
        }
        if let Some(above) = at.checked_sub(1).map(|above| &mut parts[above]) {
            let count = above.one.clone().rev().take_while(|line| blank(*line)).count() as u32;
            (above.one.end, above.other.end) = (above.one.end - count, above.other.end - count);
            (parts[at].one.start, parts[at].other.start) =
                (parts[at].one.start - count, parts[at].other.start - count);
        }
    }
}

/// The changes that make the other side's lines of the one's. The search for
/// shared lines begins with the lesser text, whichever side that is, as it may
/// choose others from the other end and the sides are to be equals.
fn between_the_sides(texts: &Texts, place: &Ranges) -> Vec<Change> {
    let (one, other) = (texts.of(Side::One), texts.of(Side::Other));
    let of_one = || one.iter(place.one.clone());
    let of_other = || other.iter(place.other.clone());
    if one.text(place.one.clone()) <= other.text(place.other.clone()) {
        return exact_changes(of_one(), of_other());
    }
    let turned = |change: Change| Change { old: change.new, new: change.old };
    exact_changes(of_other(), of_one()).into_iter().map(turned).collect()
}

/// Cuts the shared parts out of a place, each marked as such, or nothing if
/// there is none to cut out.
pub(super) fn split(texts: &Texts, place: &Ranges) -> Option<Vec<(bool, Ranges)>> {
    let parts = parts(texts, place, BETWEEN_LEAST + 1);
    if !parts.iter().any(|part| part.shared) {
        return None;
    }
    let before = lines_before(texts, place, &parts);
    let sense = |at: usize| {
        let part = &parts[at];
        if part.shared || before[at].is_empty() {
            return part.shared || is_own(texts, (&parts, &before), at);
        }
        let sides = [(Side::One, &part.one), (Side::Other, &part.other)];
        let depth_of = |side: Side, lines: &Range<u32>| depth(texts.of(side).text(lines.clone()));
        let depth_before = depth_of(Side::Base, &before[at]);
        sides.into_iter().all(|(side, lines)| is_whole(texts.of(side), lines))
            || sides.into_iter().all(|(side, lines)| depth_of(side, lines) == depth_before)
    };
    if !(0..parts.len()).all(sense) {
        return None;
    }
    let ranges =
        |(part, base): (Part, _)| (part.shared, Ranges { base, one: part.one, other: part.other });
    Some(parts.into_iter().zip(before).map(ranges).collect())
}

/// Whether the lines of a difference mean the same without the shared ones
/// beside them, so that one side's can stand below the other's. They are
/// whole, and from shared ones that both added there a blank line parts them,
/// or all are of one kind. `before` has the lines before of each part.
pub(super) fn is_own(texts: &Texts, (parts, before): (&[Part], &[Range<u32>]), at: usize) -> bool {
    let one = texts.of(Side::One);
    let added = |part: &usize| *part < parts.len() && before[*part].is_empty();
    let above = at.checked_sub(1).filter(added).map(|above| parts[above].one.clone());
    let below = Some(at + 1).filter(added).map(|below| parts[below].one.clone());
    let (above, below) =
        (above.map(|lines| one.line(lines.end - 1)), below.map(|lines| one.line(lines.start)));
    [(Side::One, &parts[at].one), (Side::Other, &parts[at].other)].into_iter().all(
        |(side, lines)| {
            let text = texts.of(side);
            if lines.is_empty() {
                return true;
            }
            let (first, last) = (text.line(lines.start), text.line(lines.end - 1));
            is_whole(text, lines)
                && above.is_none_or(|above| are_of_one_kind(above, first))
                && below.is_none_or(|below| are_of_one_kind(last, below))
        },
    )
}

/// Whether two lines one below the other are two of the same, as far as one
/// can tell by how they start: two `use` lines, two keys with their values,
/// two items with a `-`. A blank line parts all.
fn are_of_one_kind(above: &[u8], below: &[u8]) -> bool {
    is_blank(above) || is_blank(below) || start_of(above) == start_of(below)
}

/// What a line starts with: its sign or its word, nothing in place of a word
/// that is a key, and the sign and the word of a tag. A word longer than
/// [`START_READ`] is as good as its start.
fn start_of(line: &[u8]) -> Vec<String> {
    let text = &line[indent_of(line).len()..];
    let text = String::from_utf8_lossy(&text[..text.len().min(START_READ)]);
    let pieces = words::pieces(&text);
    let mut pieces = pieces.iter().filter(|piece| piece.kind != Kind::Space);
    let Some(first) = pieces.next() else { return Vec::new() };
    let text_of = |piece: &words::Piece| text[piece.range.clone()].to_string();
    match (first.kind, pieces.next().map(text_of)) {
        (Kind::Word, Some(sign)) if matches!(&*sign, "=" | ":") => Vec::new(),
        (Kind::Sign, Some(name)) if text.starts_with('<') => vec![text_of(first), name],
        _ => vec![text_of(first)],
    }
}

/// Whether lines can stand by themselves: every bracket they open is closed,
/// and the text below them goes on no deeper than they began, so that no block
/// is left open.
fn is_whole(text: &Text, lines: &Range<u32>) -> bool {
    let with_text = |lines: Range<u32>| text.iter(lines).find(|line| !is_blank(line));
    let Some(first) = with_text(lines.clone()) else { return true };
    let below = with_text(lines.end..text.len().min(lines.end + BLANKS_MAX));
    depth(text.text(lines.clone())) == 0 && !below.is_some_and(|line| is_deeper(line, first))
}

/// Whether lines that one side put in beside others belong to none of these:
/// they are whole, and no deeper than the line above them.
pub(super) fn stands_alone(text: &Text, lines: &Range<u32>) -> bool {
    let with_text = |mut lines: Range<u32>| lines.find(|line| !is_blank(text.line(*line)));
    let above = lines.start.checked_sub(1).map(|above| text.line(above));
    let first = with_text(lines.clone()).map(|first| text.line(first));
    let goes_on =
        above.zip(first).is_some_and(|(above, first)| !is_blank(above) && is_deeper(first, above));
    is_whole(text, lines) && !goes_on
}

fn is_deeper(line: &[u8], first: &[u8]) -> bool {
    indent_of(line).len() > indent_of(first).len()
}

/// How many more brackets open than close.
fn depth(lines: &[u8]) -> i64 {
    lines
        .iter()
        .map(|byte| match byte {
            b'(' | b'[' | b'{' => 1,
            b')' | b']' | b'}' => -1,
            _ => 0,
        })
        .sum()
}

/// Gives each part its lines of the text before: those that the part's lines
/// were made of, as far as one can tell by their words. A line that is like
/// none goes to a difference, where the person may see it.
pub(super) fn lines_before(texts: &Texts, place: &Ranges, parts: &[Part]) -> Vec<Range<u32>> {
    let count = place.base.len();
    let [by_one, by_other] = [Side::One, Side::Other].map(|side| {
        let before = Lines::new(texts.of(Side::Base).text(place.base.clone()));
        let after = Lines::new(texts.of(side).text(place.of(side)));
        let start = place.of(side).start;
        let mut part_of = vec![None; count];
        for (old, new) in
            pairs(&Change { old: 0..before.len(), new: 0..after.len() }, &before, &after)
        {
            let end_of =
                |part: &Part| if side == Side::One { part.one.end } else { part.other.end };
            part_of[old as usize] = Some(parts.partition_point(|part| end_of(part) <= start + new));
        }
        part_of
    });
    // The first line before of each part, and the end.
    let mut starts = vec![count; parts.len() + 1];
    starts[0] = 0;
    let mut part = 0;
    for line in 0..count {
        let wanted = match (by_one[line], by_other[line]) {
            (Some(one), Some(other)) if one != other => None,
            (one, other) => one.or(other),
        };
        let difference =
            || if parts[part].shared && part + 1 < parts.len() { part + 1 } else { part };
        let next = wanted.unwrap_or_else(difference).max(part);
        starts[part + 1..=next].fill(line);
        part = next;
    }
    let base = |part: usize| {
        place.base.start + starts[part] as u32..place.base.start + starts[part + 1] as u32
    };
    (0..parts.len()).map(base).collect()
}
