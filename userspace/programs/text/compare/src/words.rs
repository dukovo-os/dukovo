// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What changed inside a line or a paragraph: words, as Unicode ends them,
//! each sign by itself, and the spaces beside them.

use std::ops::Range;

use imara_diff::{Algorithm, Diff, InternedInput};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::compare::Change;

/// The bytes of both texts up to which words are told apart. In longer ones,
/// such as a script packed into one line, everything between the first and the
/// last difference counts as changed.
const WORDS_MAX: usize = 64 * 1024;

/// The pieces of both texts among which Myers' search looks for the equal
/// ones, which takes it 10 ms at most. Its time grows with the square where
/// two texts of a few signs differ everywhere, so in longer texts everything
/// between the first and the last difference is one change.
const PIECES_MAX: usize = 4096;

/// In [`respaced`]: a word that stands for none from before.
const NO_WORD: usize = usize::MAX;

/// What changed between two lines or paragraphs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangedWords {
    /// The changed bytes of each text, from left to right.
    Some {
        /// Of the old text.
        old: Vec<Range<usize>>,
        /// Of the new text.
        new: Vec<Range<usize>>,
    },
    /// More than 60 percent of the letters and signs changed. Marking them
    /// says nothing, so the whole lines are best shown as changed.
    All,
}

/// Finds the words that changed between two lines or paragraphs.
///
/// Words end where Unicode's rules end them. A name as programs have them is
/// one word, and where only a part of it changed, as `name` in `find_name`, it
/// is the part that is given. Every sign stands for itself, and the spaces
/// beside a word that came or went go with it.
#[must_use]
pub fn changed_words(old: &str, new: &str) -> ChangedWords {
    let marks = if old.len() + new.len() > WORDS_MAX {
        between_the_ends(old, new)
    } else {
        Marking::of(old, new)
    };
    let changed = letters_in(old, &marks.old) + letters_in(new, &marks.new);
    let whole = letters(old) + letters(new);
    if changed * 5 > whole * 3 {
        return ChangedWords::All;
    }
    ChangedWords::Some { old: marks.old, new: marks.new }
}

fn letters(text: &str) -> usize {
    text.chars().filter(|letter| !letter.is_whitespace()).count()
}

fn letters_in(text: &str, ranges: &[Range<usize>]) -> usize {
    ranges.iter().map(|range| letters(&text[range.clone()])).sum()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Word,
    Sign,
    Space,
}

/// A word, a sign or a run of spaces, by its place in the text.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub kind: Kind,
    pub range: Range<usize>,
}

/// A text in pieces, without a gap between them.
pub(crate) fn pieces(text: &str) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    for (start, found) in text.split_word_bound_indices() {
        let range = start..start + found.len();
        if found.chars().all(char::is_whitespace) {
            match pieces.last_mut() {
                Some(last) if last.kind == Kind::Space => last.range.end = range.end,
                _ => pieces.push(Piece { kind: Kind::Space, range }),
            }
        } else if found.chars().any(|letter| letter.is_alphanumeric() || letter == '_') {
            split_at_signs(found, start, &mut pieces);
        } else {
            pieces.push(Piece { kind: Kind::Sign, range });
        }
    }
    pieces
}

/// Unicode keeps `list.len` and `a:b` whole, as it does `3.14` and `can't`.
/// In code the first two are words with a sign between them.
fn split_at_signs(word: &str, at: usize, pieces: &mut Vec<Piece>) {
    let bytes = word.as_bytes();
    let digit = |place: Option<&u8>| place.is_some_and(u8::is_ascii_digit);
    let mut start = 0;
    for (place, byte) in bytes.iter().enumerate() {
        let in_number = place > 0 && digit(bytes.get(place - 1)) && digit(bytes.get(place + 1));
        if !matches!(byte, b'.' | b':' | b',' | b';') || in_number {
            continue;
        }
        if start < place {
            pieces.push(Piece { kind: Kind::Word, range: at + start..at + place });
        }
        pieces.push(Piece { kind: Kind::Sign, range: at + place..at + place + 1 });
        start = place + 1;
    }
    if start < bytes.len() {
        pieces.push(Piece { kind: Kind::Word, range: at + start..at + bytes.len() });
    }
}

/// The changes between two lists of pieces, by their numbers.
pub(crate) fn piece_changes(
    (old, old_pieces): (&str, &[Piece]),
    (new, new_pieces): (&str, &[Piece]),
) -> Vec<Change> {
    if old_pieces.len() + new_pieces.len() > PIECES_MAX {
        let same = |(from, to): &(&Piece, &Piece)| old[from.range.clone()] == new[to.range.clone()];
        let start = old_pieces.iter().zip(new_pieces).take_while(same).count();
        let most = old_pieces.len().min(new_pieces.len()) - start;
        let ends = old_pieces.iter().rev().zip(new_pieces.iter().rev());
        let end = ends.take(most).take_while(same).count();
        let between = |pieces: &[Piece]| start as u32..(pieces.len() - end) as u32;
        let change = Change { old: between(old_pieces), new: between(new_pieces) };
        let differs = !change.old.is_empty() || !change.new.is_empty();
        return differs.then_some(change).into_iter().collect();
    }
    let mut input = InternedInput::default();
    input.update_before(old_pieces.iter().map(|piece| &old[piece.range.clone()]));
    input.update_after(new_pieces.iter().map(|piece| &new[piece.range.clone()]));
    let mut diff = Diff::compute(Algorithm::Myers, &input);
    diff.postprocess_no_heuristic(&input);
    diff.hunks().map(|hunk| Change { old: hunk.before, new: hunk.after }).collect()
}

/// One text without its spaces.
struct Words<'t> {
    text: &'t str,
    words: Vec<Piece>,
}

impl<'t> Words<'t> {
    fn of(text: &'t str) -> Self {
        let mut words = pieces(text);
        words.retain(|piece| piece.kind != Kind::Space);
        Self { text, words }
    }

    /// The spaces before word `at`, or after the last one.
    fn gap(&self, at: usize) -> Range<usize> {
        let start = if at == 0 { 0 } else { self.words[at - 1].range.end };
        start..self.words.get(at).map_or(self.text.len(), |word| word.range.start)
    }

    fn gap_text(&self, at: usize) -> &'t str {
        &self.text[self.gap(at)]
    }
}

/// `changed` with the spaces of `spaced`, which has the words of `before` and
/// other spaces between them. A space stays where the words beside it are not
/// those from before, or where `changed` has another one there than `before`.
/// Nothing, if the texts are too long to tell which word became which.
pub(crate) fn respaced(before: &str, spaced: &str, changed: &str) -> Option<String> {
    let [before, spaced, changed] = [before, spaced, changed].map(Words::of);
    if before.words.len() + changed.words.len() > PIECES_MAX {
        return None;
    }
    // For each word of `changed` the one before that it is or stands for,
    // counted from 1, with the start and the end of the text as words too.
    let mut was = vec![0];
    let mut old = 0;
    for change in piece_changes((before.text, &before.words), (changed.text, &changed.words)) {
        was.extend(old + 1..=change.old.start as usize);
        old = change.old.end as usize;
        if change.old.len() == change.new.len() {
            was.extend(change.old.map(|word| word as usize + 1));
        } else {
            was.extend(change.new.map(|_| NO_WORD));
        }
    }
    was.extend(old + 1..=before.words.len() + 1);
    let mut text = String::new();
    for at in 0..=changed.words.len() {
        let gap = changed.gap_text(at);
        let beside = was[at] != NO_WORD && was[at] + 1 == was[at + 1];
        text +=
            if beside && before.gap_text(was[at]) == gap { spaced.gap_text(was[at]) } else { gap };
        text += changed.words.get(at).map_or("", |word| &changed.text[word.range.clone()]);
    }
    Some(text)
}

/// The ranges found so far, in order and apart from one another.
#[derive(Default)]
struct Marking {
    old: Vec<Range<usize>>,
    new: Vec<Range<usize>>,
}

fn mark(marks: &mut Vec<Range<usize>>, range: Range<usize>) {
    if range.is_empty() {
        return;
    }
    match marks.last_mut() {
        Some(last) if last.end >= range.start => last.end = last.end.max(range.end),
        _ => marks.push(range),
    }
}

impl Marking {
    fn of(old: &str, new: &str) -> Self {
        let (old, new) = (Words::of(old), Words::of(new));
        let changes = piece_changes((old.text, &old.words), (new.text, &new.words));
        let mut marks = Self::default();
        // Before the first word that is the same, a gap is looked at only if
        // no change lies there, which looks at it itself.
        let (mut old_at, mut new_at, mut after_change) = (0, 0, false);
        let wide = |range: Range<u32>| range.start as usize..range.end as usize;
        for change in changes {
            let (old_words, new_words) = (&wide(change.old), &wide(change.new));
            marks.same(&old, &new, old_at, new_at, old_words.start - old_at, after_change, true);
            marks.change(&old, &new, old_words, new_words);
            (old_at, new_at, after_change) = (old_words.end, new_words.end, true);
        }
        let left = old.words.len() - old_at;
        marks.same(&old, &new, old_at, new_at, left, after_change, false);
        marks
    }

    /// Marks the spaces that differ between `count` equal words.
    #[expect(clippy::too_many_arguments, reason = "two places in two texts and their sides")]
    fn same(
        &mut self,
        old: &Words<'_>,
        new: &Words<'_>,
        old_at: usize,
        new_at: usize,
        count: usize,
        after_change: bool,
        before_change: bool,
    ) {
        let first = usize::from(after_change);
        let last = if before_change { count } else { count + 1 };
        for gap in first..last {
            if old.gap_text(old_at + gap) != new.gap_text(new_at + gap) {
                mark(&mut self.old, old.gap(old_at + gap));
                mark(&mut self.new, new.gap(new_at + gap));
            }
        }
    }

    fn change(
        &mut self,
        old: &Words<'_>,
        new: &Words<'_>,
        old_words: &Range<usize>,
        new_words: &Range<usize>,
    ) {
        let same_before = old.gap_text(old_words.start) == new.gap_text(new_words.start);
        let same_after = old.gap_text(old_words.end) == new.gap_text(new_words.end);
        if same_before && same_after && self.parts(old, new, old_words, new_words) {
            return;
        }
        let whole = |words: &Words<'_>, range: &Range<usize>, before: bool, after: bool| {
            let (first, last) = (words.gap(range.start), words.gap(range.end));
            (if before { first.start } else { first.end })..(if after {
                last.end
            } else {
                last.start
            })
        };
        if old_words.is_empty() || new_words.is_empty() {
            // One gap has become two, or two one: the gap that is the same
            // stays, and the other goes with the words.
            let (more, more_words, fewer, place) = if old_words.is_empty() {
                (new, new_words, old, old_words.start)
            } else {
                (old, old_words, new, new_words.start)
            };
            let gap = fewer.gap_text(place);
            let after = gap == more.gap_text(more_words.start);
            let before = !after;
            let neither = before && gap != more.gap_text(more_words.end);
            let marked = whole(more, more_words, before, after || neither);
            let gap = if neither { fewer.gap(place) } else { 0..0 };
            if old_words.is_empty() {
                mark(&mut self.old, gap);
                mark(&mut self.new, marked);
            } else {
                mark(&mut self.old, marked);
                mark(&mut self.new, gap);
            }
            return;
        }
        mark(&mut self.old, whole(old, old_words, !same_before, !same_after));
        mark(&mut self.new, whole(new, new_words, !same_before, !same_after));
    }

    /// Marks parts of names where as many words came as went and a part of
    /// one is the same. Else it does nothing, and says so.
    fn parts(
        &mut self,
        old: &Words<'_>,
        new: &Words<'_>,
        old_words: &Range<usize>,
        new_words: &Range<usize>,
    ) -> bool {
        if old_words.len() != new_words.len() {
            return false;
        }
        let pairs = || old.words[old_words.clone()].iter().zip(&new.words[new_words.clone()]);
        let differing = |(from, to): (&Piece, &Piece)| {
            differing_parts(&old.text[from.range.clone()], &new.text[to.range.clone()])
        };
        if !pairs().any(|pair| differing(pair).is_some()) {
            return false;
        }
        for (number, (from, to)) in pairs().enumerate() {
            let (old_gap, new_gap) = (old_words.start + number, new_words.start + number);
            if number > 0 && old.gap_text(old_gap) != new.gap_text(new_gap) {
                mark(&mut self.old, old.gap(old_gap));
                mark(&mut self.new, new.gap(new_gap));
            }
            let (old_part, new_part) =
                differing((from, to)).unwrap_or((0..from.range.len(), 0..to.range.len()));
            let at = |word: &Piece, part: Range<usize>| {
                word.range.start + part.start..word.range.start + part.end
            };
            mark(&mut self.old, at(from, old_part));
            mark(&mut self.new, at(to, new_part));
        }
        true
    }
}

/// What lies between the equal parts that two names start with and end with,
/// if they share a part that is more than a line or a number.
fn differing_parts(old: &str, new: &str) -> Option<(Range<usize>, Range<usize>)> {
    let (old_parts, new_parts) = (name_parts(old), name_parts(new));
    let pairs = || old_parts.iter().zip(&new_parts);
    let first = pairs().take_while(|(a, b)| a == b).count();
    let most = old_parts.len().min(new_parts.len()) - first;
    let ends = old_parts.iter().rev().zip(new_parts.iter().rev());
    let last = ends.take(most).take_while(|(a, b)| a == b).count();
    let shared = old_parts[..first].iter().chain(&old_parts[old_parts.len() - last..]);
    if !shared.into_iter().any(|part| part.contains(char::is_alphabetic)) {
        return None;
    }
    let between = |parts: &[&str]| {
        let start = parts[..first].iter().map(|part| part.len()).sum();
        let middle: usize = parts[first..parts.len() - last].iter().map(|part| part.len()).sum();
        start..start + middle
    };
    Some((between(&old_parts), between(&new_parts)))
}

/// The parts of a name: `find`, `_` and `near` of `find_near`, `HTTP` and
/// `Server` of `HTTPServer`, `row` and `12` of `row12`.
fn name_parts(name: &str) -> Vec<&str> {
    let letters: Vec<(usize, char)> = name.char_indices().collect();
    let mut parts = Vec::new();
    let mut start = 0;
    for at in 1..letters.len() {
        let (place, letter) = letters[at];
        let before = letters[at - 1].1;
        let next = letters.get(at + 1).map(|(_, next)| *next);
        let hump = letter.is_uppercase()
            && (before.is_lowercase() || next.is_some_and(char::is_lowercase));
        let number = letter.is_numeric() != before.is_numeric();
        if hump || number || letter == '_' || before == '_' {
            parts.push(&name[start..place]);
            start = place;
        }
    }
    if !name.is_empty() {
        parts.push(&name[start..]);
    }
    parts
}

/// What lies between the equal ends of two long texts.
fn between_the_ends(old: &str, new: &str) -> Marking {
    let same = |(a, b): &(u8, u8)| a == b;
    let mut start = old.bytes().zip(new.bytes()).take_while(same).count();
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let most = old.len().min(new.len()) - start;
    let mut end = old.bytes().rev().zip(new.bytes().rev()).take(most).take_while(same).count();
    while !old.is_char_boundary(old.len() - end) || !new.is_char_boundary(new.len() - end) {
        end -= 1;
    }
    let mut marks = Marking::default();
    mark(&mut marks.old, start..old.len() - end);
    mark(&mut marks.new, start..new.len() - end);
    marks
}
