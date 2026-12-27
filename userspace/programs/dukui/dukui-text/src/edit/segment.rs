// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Characters (grapheme clusters), words and line breaks, by ICU4X's
//! segmenters, over a source read a paragraph at a time. Words come from
//! ICU4X's automatic segmenter, which finds the words of Thai, Lao, Khmer
//! and Burmese with its models and those of Chinese and Japanese with its
//! dictionary.

use std::cell::OnceCell;
use std::ops::Range;
use std::rc::Rc;

use icu_segmenter::options::WordBreakInvariantOptions;
use icu_segmenter::{GraphemeClusterSegmenter, WordSegmenter};

use super::Source;

/// How many paragraphs a reader keeps: those of the cursors of one intent
/// and the paragraphs beside them.
const KEPT: usize = 4;

/// How far a piece of a long paragraph reaches on each side of the offset
/// it is read for. The characters and words near a cursor depend on no
/// text further away, so a key in a paragraph of megabytes, a log or a
/// minified file, segments a few kilobytes.
const REACH: usize = 4096;

/// How far before a cut in a long paragraph a piece looks for a space to
/// cut at instead, where characters and words break whatever comes before.
const CUT_LOOK: usize = 256;

/// Whether `c` ends a paragraph: one of Unicode's mandatory line breaks,
/// as a document's lines end.
#[must_use]
pub fn is_break(c: char) -> bool {
    matches!(c, '\n' | '\u{b}' | '\u{c}' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// The bytes of the line break `text` starts with: none when it starts
/// with none.
pub(crate) fn break_starting(text: &str) -> usize {
    if text.starts_with("\r\n") {
        return 2;
    }
    text.chars().next().filter(|&c| is_break(c)).map_or(0, char::len_utf8)
}

/// The bytes of the line break `text` ends with.
pub(crate) fn break_ending(text: &str) -> usize {
    if text.ends_with("\r\n") {
        return 2;
    }
    text.chars().next_back().filter(|&c| is_break(c)).map_or(0, char::len_utf8)
}

#[cfg(test)]
thread_local! {
    /// The bytes this thread's readers have segmented, which the tests of
    /// the work for each key count.
    pub(crate) static SEGMENTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn segmented(bytes: usize) {
    SEGMENTED.with(|count| count.set(count.get() + bytes));
}

#[cfg(not(test))]
fn segmented(_: usize) {}

/// The grapheme cluster boundaries of `text`, its start and end among
/// them: the places a person's characters, counted or cut, begin and end.
#[must_use]
pub fn graphemes(text: &str) -> Vec<usize> {
    segmented(text.len());
    let mut bounds: Vec<usize> = GraphemeClusterSegmenter::new().segment_str(text).collect();
    if bounds.first() != Some(&0) {
        bounds.insert(0, 0);
    }
    if bounds.last() != Some(&text.len()) {
        bounds.push(text.len());
    }
    bounds
}

/// The word segments of `text`, each with whether it is a word (letters or
/// digits) rather than spaces or punctuation. A segment with a letter or a
/// digit is a word even where ICU4X gives it no word type, as it gives
/// some Devanagari words with a virama.
fn words(text: &str) -> Vec<(Range<usize>, bool)> {
    segmented(text.len());
    let segmenter = WordSegmenter::new_auto(WordBreakInvariantOptions::default());
    let mut segments = Vec::new();
    let mut start = 0;
    for (end, kind) in segmenter.segment_str(text).iter_with_word_type() {
        if end > start {
            let word = kind.is_word_like() || text[start..end].chars().any(char::is_alphanumeric);
            segments.push((start..end, word));
        }
        start = end;
    }
    segments
}

/// The word segments of `text`, whose grapheme boundaries are `bounds`,
/// joined where ICU4X's models for one script find a boundary inside a
/// character that mixes scripts.
fn whole_words(text: &str, bounds: &[usize]) -> Vec<(Range<usize>, bool)> {
    let mut joined: Vec<(Range<usize>, bool)> = Vec::new();
    for (range, word) in words(text) {
        match joined.last_mut() {
            Some(last) if bounds.binary_search(&last.0.end).is_err() => {
                last.0.end = range.end;
                last.1 |= word;
            }
            _ => joined.push((range, word)),
        }
    }
    joined
}

/// Where each word of `text` starts, as Ctrl+Left stops: the screen
/// reader's word steps, which then agree with the person's own in Thai,
/// Lao, Khmer, Burmese, Chinese and Japanese too.
#[must_use]
pub fn word_starts(text: &str) -> Vec<usize> {
    whole_words(text, &graphemes(text))
        .into_iter()
        .filter(|(_, word)| *word)
        .map(|(range, _)| range.start)
        .collect()
}

/// Whether a character holds an emoji sequence, which Backspace deletes
/// whole: a joined family, a skin tone, a flag, a keycap or a tag
/// sequence.
fn is_emoji_sequence(cluster: &str) -> bool {
    cluster.chars().any(|c| {
        matches!(c,
            '\u{200d}' | '\u{fe0f}' | '\u{20e3}'
            | '\u{1f3fb}'..='\u{1f3ff}'
            | '\u{1f1e6}'..='\u{1f1ff}'
            | '\u{e0020}'..='\u{e007f}')
    })
}

/// A paragraph's text, or in a long paragraph the part of it around the
/// offset it was read for, with its characters and words found when first
/// asked for.
pub(crate) struct Piece {
    /// The paragraph, in the source.
    pub(crate) range: Range<usize>,
    /// Where `text` starts in the source: the paragraph's start, or a cut
    /// in a long one.
    start: usize,
    text: String,
    bounds: OnceCell<Vec<usize>>,
    words: OnceCell<Vec<(Range<usize>, bool)>>,
}

impl Piece {
    fn new(range: Range<usize>, start: usize, text: String) -> Piece {
        Piece { range, start, text, bounds: OnceCell::new(), words: OnceCell::new() }
    }

    /// Where `text` ends in the source.
    fn end(&self) -> usize {
        self.start + self.text.len()
    }

    /// Whether the piece holds `offset` and what is around it: the whole
    /// paragraph does, and a part of a long one does away from its cuts.
    fn covers(&self, offset: usize) -> bool {
        (self.start..=self.end()).contains(&offset)
            && (self.start == self.range.start || offset - self.start >= REACH / 2)
            && (self.end() == self.range.end || self.end() - offset >= REACH / 2)
    }

    /// The grapheme boundaries, in the piece's own offsets.
    fn bounds(&self) -> &[usize] {
        self.bounds.get_or_init(|| graphemes(&self.text))
    }

    /// The word segments, as [`whole_words`] gives them.
    fn words(&self) -> &[(Range<usize>, bool)] {
        self.words.get_or_init(|| whole_words(&self.text, self.bounds()))
    }

    /// `offset` in the piece's own offsets, within it.
    fn local(&self, offset: usize) -> usize {
        offset.clamp(self.start, self.end()) - self.start
    }

    /// The grapheme boundary at or before `offset`.
    pub(crate) fn floor(&self, offset: usize) -> usize {
        let local = self.local(offset);
        let bounds = self.bounds();
        let at = bounds.partition_point(|&bound| bound <= local);
        self.start + bounds[at.saturating_sub(1)]
    }

    /// Whether `offset` is a grapheme boundary.
    pub(crate) fn is_boundary(&self, offset: usize) -> bool {
        (self.start..=self.end()).contains(&offset)
            && self.bounds().binary_search(&(offset - self.start)).is_ok()
    }

    /// The grapheme boundary after `offset`, or the piece's end.
    pub(crate) fn next(&self, offset: usize) -> usize {
        let local = self.local(offset);
        let bounds = self.bounds();
        let at = bounds.partition_point(|&bound| bound <= local);
        self.start + bounds.get(at).copied().unwrap_or(self.text.len())
    }

    /// The grapheme boundary before `offset`, or the piece's start.
    pub(crate) fn previous(&self, offset: usize) -> usize {
        let local = self.local(offset);
        let bounds = self.bounds();
        let at = bounds.partition_point(|&bound| bound < local);
        self.start + bounds[at.saturating_sub(1)]
    }

    /// Where Backspace at `offset` starts deleting: the character before
    /// it whole when it is one code point or an emoji sequence, and its
    /// last code point otherwise, so a vowel sign or an accent typed
    /// wrong goes alone.
    pub(crate) fn backspace(&self, offset: usize) -> usize {
        let start = self.previous(offset);
        let cluster = &self.text[self.local(start)..self.local(offset)];
        let mut chars = cluster.chars();
        match chars.next_back() {
            Some(last) if chars.next().is_some() && !is_emoji_sequence(cluster) => {
                offset - last.len_utf8()
            }
            _ => start,
        }
    }

    /// The word around `offset`, or the spaces or punctuation there when
    /// no word touches it.
    pub(crate) fn word_around(&self, offset: usize) -> Range<usize> {
        let local = self.local(offset);
        let words = self.words();
        let Some(last) = words.len().checked_sub(1) else {
            return offset..offset;
        };
        let mut at = words.iter().position(|(range, _)| range.contains(&local)).unwrap_or(last);
        if !words[at].1 && at > 0 && words[at].0.start == local && words[at - 1].1 {
            at -= 1;
        }
        let range = &words[at].0;
        self.start + range.start..self.start + range.end
    }

    /// The end of the first word that ends after `offset`: in a part of a
    /// long paragraph with no word after it, the part's end, from which
    /// the next piece goes on.
    pub(crate) fn word_end_after(&self, offset: usize) -> Option<usize> {
        let local = self.local(offset);
        self.words()
            .iter()
            .find(|(range, word)| *word && range.end > local)
            .map(|(range, _)| self.start + range.end)
            .or_else(|| (self.end() < self.range.end).then(|| self.end()))
    }

    /// The start of the last word that starts before `offset`: in a part
    /// of a long paragraph with no word before it, the part's start.
    pub(crate) fn word_start_before(&self, offset: usize) -> Option<usize> {
        let local = self.local(offset);
        self.words()
            .iter()
            .rev()
            .find(|(range, word)| *word && range.start < local)
            .map(|(range, _)| self.start + range.start)
            .or_else(|| (self.start > self.range.start).then_some(self.start))
    }
}

/// A source read a paragraph at a time, keeping the last few paragraphs
/// read.
pub(crate) struct Reader<'a> {
    source: &'a dyn Source,
    len: usize,
    pieces: Vec<Rc<Piece>>,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(source: &'a dyn Source) -> Reader<'a> {
        Reader { source, len: source.len(), pieces: Vec::with_capacity(KEPT) }
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// The paragraph that holds `offset`, a character boundary.
    pub(crate) fn paragraph(&self, offset: usize) -> Range<usize> {
        if let Some(piece) = self
            .pieces
            .iter()
            .find(|piece| piece.range.contains(&offset) || piece.range.end == offset)
        {
            return piece.range.clone();
        }
        self.source.paragraph(offset.min(self.len))
    }

    /// The paragraph that holds `offset`, with its text: in a long
    /// paragraph, the part of it within [`REACH`] of `offset`.
    pub(crate) fn piece(&mut self, offset: usize) -> Rc<Piece> {
        self.piece_of(offset, false)
    }

    /// The paragraph that holds `offset`, with all of its text, for what
    /// counts from the paragraph's start.
    fn whole(&mut self, offset: usize) -> Rc<Piece> {
        self.piece_of(offset, true)
    }

    fn piece_of(&mut self, offset: usize, whole: bool) -> Rc<Piece> {
        let offset = offset.min(self.len);
        if let Some(at) = self.pieces.iter().position(|piece| {
            piece.covers(offset) && (!whole || (piece.start..piece.end()) == piece.range)
        }) {
            return Rc::clone(&self.pieces[at]);
        }
        let range = self.source.paragraph(offset);
        let (mut start, mut end) = (range.start, range.end);
        if !whole && offset - range.start > REACH {
            start = self.cut(offset - REACH, range.start);
        }
        if !whole && range.end - offset > REACH {
            end = self.cut(offset + REACH, offset);
        }
        let text = self.source.slice(start..end).into_owned();
        let piece = Rc::new(Piece::new(range, start, text));
        if self.pieces.len() == KEPT {
            self.pieces.remove(0);
        }
        self.pieces.push(Rc::clone(&piece));
        piece
    }

    /// Where to cut a long paragraph near `at`, past `floor`, a character
    /// boundary: before the last space in the few bytes before `at`,
    /// where characters and words break whatever comes before it, or at
    /// the character boundary at `at` when there is none.
    fn cut(&self, at: usize, floor: usize) -> usize {
        let at = self.source.floor_char(at);
        let from = self.source.floor_char(at.saturating_sub(CUT_LOOK).max(floor));
        let text = self.source.slice(from..at);
        text.rfind(char::is_whitespace).map_or(at, |space| from + space)
    }

    /// Whether `offset` is between two characters of ASCII, which are never
    /// parts of one but in a line break of two: most places in code are, and
    /// no paragraph is read to find that out. Replace All asks it of ten
    /// thousand places at once.
    fn between_ascii(&self, offset: usize) -> bool {
        if offset == 0 || offset >= self.len {
            return false;
        }
        let around = offset - 1..offset + 1;
        let whole = |at: usize| self.source.floor_char(at) == at;
        if ![around.start, offset, around.end].into_iter().all(whole) {
            return false;
        }
        let two = self.source.slice(around);
        two.is_ascii() && two != "\r\n"
    }

    /// `offset` within the source and on a grapheme boundary: at or before
    /// it, and never inside a line break.
    pub(crate) fn snap(&mut self, offset: usize) -> usize {
        let mut offset = offset.min(self.len);
        if self.between_ascii(offset) {
            return offset;
        }
        let mut range = self.source.paragraph(offset);
        if range.is_empty()
            && offset > 0
            && self.source.break_before(offset) == 1
            && self.source.break_at(offset) == 1
            && self.source.slice(offset - 1..offset + 1) == "\r\n"
        {
            offset -= 1;
            range = self.source.paragraph(offset);
        }
        let offset = offset.clamp(range.start, range.end);
        self.piece(offset).floor(offset)
    }

    /// The paragraph after `paragraph`.
    pub(crate) fn next_paragraph(&self, paragraph: &Range<usize>) -> Option<Range<usize>> {
        if paragraph.end >= self.len {
            return None;
        }
        let gap = self.source.break_at(paragraph.end);
        (gap > 0).then(|| self.source.paragraph(paragraph.end + gap))
    }

    /// The paragraph before `paragraph`.
    pub(crate) fn previous_paragraph(&self, paragraph: &Range<usize>) -> Option<Range<usize>> {
        if paragraph.start == 0 {
            return None;
        }
        let gap = self.source.break_before(paragraph.start);
        (gap > 0).then(|| self.source.paragraph(paragraph.start - gap))
    }

    /// Where the paragraph after `paragraph` starts: past its line break.
    pub(crate) fn after_break(&self, paragraph: &Range<usize>) -> usize {
        paragraph.end + self.source.break_at(paragraph.end)
    }

    /// Where the paragraph before `paragraph` ends: before its line break.
    pub(crate) fn before_break(&self, paragraph: &Range<usize>) -> usize {
        paragraph.start - self.source.break_before(paragraph.start)
    }

    /// `count` characters (Unicode scalar values) before `at`, within its
    /// paragraph.
    pub(crate) fn chars_before(&mut self, at: usize, count: usize) -> usize {
        let piece = self.piece(at);
        let local = piece.local(at);
        let taken: usize = piece.text[..local].chars().rev().take(count).map(char::len_utf8).sum();
        at - taken
    }

    /// `count` characters after `at`, within its paragraph.
    pub(crate) fn chars_after(&mut self, at: usize, count: usize) -> usize {
        let piece = self.piece(at);
        let local = piece.local(at);
        let taken: usize = piece.text[local..].chars().take(count).map(char::len_utf8).sum();
        at + taken
    }

    /// Whether `typed`, typed at `at`, begins after a word boundary: the
    /// text before it in its paragraph ends a word, or `typed` starts one.
    pub(crate) fn word_ends_before(&mut self, at: usize, typed: &str) -> bool {
        let piece = self.piece(at);
        let before = &piece.text[..piece.local(at)];
        if before.is_empty() || typed.is_empty() {
            return false;
        }
        let joined = format!("{before}{typed}");
        words(&joined).iter().any(|(range, _)| range.start == before.len())
    }

    /// The paragraph that holds `offset`, counted from 0, and the
    /// characters before `offset` in it.
    pub(crate) fn line_and_column(&mut self, offset: usize) -> (usize, usize) {
        let offset = self.snap(offset);
        let index = self.source.paragraph_index(offset);
        let piece = self.whole(offset);
        let local = piece.local(offset);
        (index, piece.bounds().partition_point(|&bound| bound < local))
    }

    /// The offset at a paragraph and column, or as near as the text
    /// allows: a column past a paragraph's end at its end, and a paragraph
    /// past the last at the text's end.
    pub(crate) fn at_line_and_column(&mut self, index: usize, column: usize) -> usize {
        let Some(start) = self.source.paragraph_start(index) else {
            return self.len;
        };
        let piece = self.whole(start);
        let bounds = piece.bounds();
        piece.start + bounds.get(column).copied().unwrap_or(piece.text.len())
    }
}
