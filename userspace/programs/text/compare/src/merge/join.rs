// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Both sides' changes of one place put into one text: line by line where
//! they changed different lines, word by word where they changed different
//! words of one.

use std::collections::HashSet;
use std::ops::Range;

use super::regions::{By, Cluster, clusters, overlap, touch};
use super::texts::Texts;
use super::{Ranges, Side, alike, doubt, operators};
use crate::compare::exact_changes;
use crate::lines::{UTF8_MARK, end_of, without_end};
use crate::words::{ChangedWords, Piece, changed_words, piece_changes, pieces};

/// The longest line that is joined word by word.
const LINE_MAX: usize = 16 * 1024;

/// A text put together from pieces of others. A line without an end gets one
/// when something comes below it.
pub(super) struct Joined {
    pub text: Vec<u8>,
    line_end: &'static [u8],
}

impl Joined {
    pub fn new(line_end: &'static [u8]) -> Self {
        Self { text: Vec::new(), line_end }
    }

    /// Adds lines, and says where they are.
    pub fn push(&mut self, lines: &[u8]) -> Range<usize> {
        if !lines.is_empty() && !self.text.is_empty() && !self.text.ends_with(b"\n") {
            self.text.extend_from_slice(self.line_end);
        }
        let start = self.text.len();
        self.text.extend_from_slice(lines);
        start..self.text.len()
    }

    /// The text, its last line with or without an end as the side wants it
    /// that changed this.
    pub fn finished(mut self, texts: &Texts, place: &Ranges) -> Vec<u8> {
        match texts.last_line_ends(place) {
            Some(true) if !self.text.is_empty() && !self.text.ends_with(b"\n") => {
                self.text.extend_from_slice(self.line_end);
            }
            Some(false) => self.text.truncate(self.text.len() - end_of(&self.text).len()),
            _ => {}
        }
        self.text
    }
}

/// A place whose changes do not get in each other's way.
pub(super) struct Joining {
    pub text: Vec<u8>,
    /// Both sides changed different words of a line.
    pub words: bool,
    /// A side changed lines that the other did not.
    pub neighbors: bool,
    /// Both sides made the same change to some lines.
    pub alike: bool,
    /// The operators of different rank that are in the first line of those where
    /// two were not together before, the one that binds less first.
    pub mixed_operators: Option<(&'static str, &'static str)>,
    /// Both sides did the same thing in a line, each at its own point.
    pub done_twice: bool,
    /// The changes, by the lines of the place.
    pub clusters: Vec<Cluster>,
}

/// Joins the changes of a place, or nothing if both sides changed the same
/// words, put lines in at the same point, or one put lines in beside those the
/// other took out: they may belong to these, and go where these went. Nothing
/// either if both put in the same line at two points, where it would be twice.
pub(super) fn join(texts: &Texts, place: &Ranges) -> Option<Joining> {
    let base = texts.of(Side::Base);
    let changes = |side: Side| {
        exact_changes(base.iter(place.base.clone()), texts.of(side).iter(place.of(side)))
    };
    let clusters = clusters(&changes(Side::One), &changes(Side::Other), overlap);
    if clusters.windows(2).any(|pair| is_left_alone(&pair[0].lines, &pair[1].lines)) {
        return None;
    }
    let text_of = |side: Side, lines: &Ranges| {
        let (start, lines) = (place.of(side).start, lines.of(side));
        texts.of(side).text(start + lines.start..start + lines.end)
    };
    let of_one: HashSet<&[u8]> = put_in(&clusters, By::One, Side::One, text_of).collect();
    if put_in(&clusters, By::Other, Side::Other, text_of).any(|line| of_one.contains(line)) {
        return None;
    }
    let between = |start: u32, end: u32| {
        text_of(Side::Base, &Ranges { base: start..end, ..Ranges::default() })
    };
    let mut joined = Joined::new(texts.line_end);
    let mut joining = Joining {
        text: Vec::new(),
        words: false,
        neighbors: clusters.iter().any(|cluster| cluster.by != By::Both) || clusters.len() > 1,
        alike: false,
        mixed_operators: None,
        done_twice: false,
        clusters: Vec::new(),
    };
    let mut done = 0;
    for cluster in &clusters {
        joined.push(between(done, cluster.lines.base.start));
        done = cluster.lines.base.end;
        let [one, other] = [Side::One, Side::Other].map(|side| text_of(side, &cluster.lines));
        match cluster.by {
            By::One => drop(joined.push(one)),
            By::Other => drop(joined.push(other)),
            By::Both if one == other => {
                joining.alike = true;
                joined.push(one);
            }
            By::Both => {
                let lines = &cluster.lines;
                let count = lines.base.len();
                if count == 0 || lines.one.len() != count || lines.other.len() != count {
                    return None;
                }
                joining.words = true;
                let each = |text| <[u8]>::split_inclusive(text, |byte| *byte == b'\n');
                let before = each(text_of(Side::Base, lines));
                for ((before, one), other) in before.zip(each(one)).zip(each(other)) {
                    let line = join_line(before, one, other)?;
                    let mixed = || operators::mixed(&line, [before, one, other]);
                    joining.mixed_operators = joining.mixed_operators.or_else(mixed);
                    joining.done_twice |= doubt::is_done_twice_in(&line, [before, one, other]);
                    joined.push(&line);
                }
            }
        }
    }
    joined.push(between(done, place.base.end - place.base.start));
    joining.text = joined.finished(texts, place);
    joining.clusters = clusters;
    Some(joining)
}

/// The lines that only `side` put in, but for those without a letter, such as
/// a brace, which a text has many times.
fn put_in<'a>(
    clusters: &[Cluster],
    by: By,
    side: Side,
    text_of: impl Fn(Side, &Ranges) -> &'a [u8] + Copy,
) -> impl Iterator<Item = &'a [u8]> {
    let of_side = clusters.iter().filter(move |cluster| cluster.by == by);
    of_side.flat_map(move |cluster| {
        let each = |side: Side| {
            text_of(side, &cluster.lines).split(|byte| *byte == b'\n').map(<[u8]>::trim_ascii)
        };
        let before: HashSet<&[u8]> = each(Side::Base).collect();
        let says_something = |line: &&[u8]| line.iter().any(u8::is_ascii_alphabetic);
        each(side).filter(says_something).filter(move |line| !before.contains(line))
    })
}

/// Whether one of two changes takes lines out right beside the lines that the
/// other puts in.
fn is_left_alone(above: &Ranges, below: &Ranges) -> bool {
    let puts_in = |lines: &Ranges| lines.base.is_empty();
    let takes_out =
        |lines: &Ranges| !lines.base.is_empty() && (lines.one.is_empty() || lines.other.is_empty());
    above.base.end == below.base.start
        && (puts_in(above) && takes_out(below) || takes_out(above) && puts_in(below))
}

/// Joins two changes of one line whose words lie apart. A line of which one
/// side made another one has no words to join.
fn join_line(before: &[u8], one: &[u8], other: &[u8]) -> Option<Vec<u8>> {
    let content = |line| std::str::from_utf8(without_end(line)).ok();
    let texts = [content(before)?, content(one)?, content(other)?];
    let is_new = |side: &str| changed_words(texts[0], side) == ChangedWords::All;
    if texts.iter().any(|text| text.len() > LINE_MAX) || is_new(texts[1]) || is_new(texts[2]) {
        return None;
    }
    let mut line = join_words(texts)?.into_bytes();
    let end = if end_of(one) == end_of(before) { end_of(other) } else { end_of(one) };
    line.extend_from_slice(end);
    Some(line)
}

/// Joins two changes of a text by words and spaces, or nothing if they
/// touch.
fn join_words([before, one, other]: [&str; 3]) -> Option<String> {
    let pieces = [pieces(before), pieces(one), pieces(other)];
    let changes = |side: usize, text| piece_changes((before, &pieces[0]), (text, &pieces[side]));
    let text_of = |text: &'_ str, pieces: &[Piece], range: &Range<u32>| -> String {
        pieces[range.start as usize..range.end as usize]
            .iter()
            .map(|piece| &text[piece.range.clone()])
            .collect()
    };
    let mut joined = String::new();
    let mut done = 0;
    for cluster in clusters(&changes(1, one), &changes(2, other), touch) {
        let lines = &cluster.lines;
        joined += &text_of(before, &pieces[0], &(done..lines.base.start));
        done = lines.base.end;
        let of_one = text_of(one, &pieces[1], &lines.one);
        let of_other = text_of(other, &pieces[2], &lines.other);
        joined += match cluster.by {
            By::One => &of_one,
            By::Other => &of_other,
            By::Both if of_one == of_other => &of_one,
            By::Both => return None,
        };
    }
    joined += &text_of(before, &pieces[0], &(done..pieces[0].len() as u32));
    Some(joined)
}

/// What the answer "both" puts into a place: the changes joined where they
/// can be, else one side below the other. Lines that both put in are there
/// once, unless they belong to different blocks of each side.
pub(super) fn both(texts: &Texts, place: &Ranges, one_first: bool) -> Vec<u8> {
    if let Some(joining) = join(texts, place) {
        return joining.text;
    }
    let (one, other) = (texts.of(Side::One), texts.of(Side::Other));
    let parts = alike::parts(texts, place, 1);
    let before = alike::lines_before(texts, place, &parts);
    let sense =
        (0..parts.len()).all(|at| parts[at].shared || alike::is_own(texts, (&parts, &before), at));
    let mut joined = Joined::new(texts.line_end);
    let mut push_both = |from_one: Range<u32>, from_other: Range<u32>| {
        let (one, other) = (one.text(from_one), other.text(from_other));
        let (first, second) = if one_first { (one, other) } else { (other, one) };
        joined.push(first);
        joined.push(second);
    };
    if sense {
        for part in parts {
            let other = if part.shared { 0..0 } else { part.other };
            push_both(part.one, other);
        }
    } else {
        push_both(place.one.clone(), place.other.clone());
    }
    with_one_mark(texts, place, joined.finished(texts, place))
}

/// A place at the start of the text whose lines were put in another order: the
/// mark of UTF-8 that a side has there stays at the start and is there once.
pub(super) fn with_one_mark(texts: &Texts, place: &Ranges, text: Vec<u8>) -> Vec<u8> {
    let has_mark = |side: Side| place.of(side).start == 0 && texts.of(side).has_mark();
    if text.is_empty() || ![Side::Base, Side::One, Side::Other].into_iter().any(has_mark) {
        return text;
    }
    let lines = text.split_inclusive(|byte| *byte == b'\n');
    let plain = lines.flat_map(|line| line.strip_prefix(UTF8_MARK).unwrap_or(line));
    UTF8_MARK.iter().chain(plain).copied().collect()
}
