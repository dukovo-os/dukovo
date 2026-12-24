// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines of a card's words.
//!
//! A sentence is a row of pieces, each with its own look. Words are
//! wrapped where one stops fitting, and a word longer than a line is
//! broken inside itself, so that nothing is ever cut. What a piece says
//! on one line is written by itself, so right-to-left data is shaped
//! alone and never reorders the words around it.

use crate::canvas::Colour;
use crate::letters::{Face, Letters};

/// How many letters are tried first when a long word is broken.
const PROBE: usize = 8;

/// A piece of a sentence.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece<'a> {
    pub text: &'a str,
    pub face: Face,
    pub color: Colour,
    pub underline: bool,
}

/// What is written in one go: the words of one piece that stand on one
/// line.
#[derive(Clone, Debug)]
pub(crate) struct Run {
    /// Which piece of the sentence it is of.
    pub piece: usize,
    /// How far right of the line's start it is.
    pub x: i32,
    pub width: i32,
    pub text: String,
    pub face: Face,
    pub color: Colour,
    pub underline: bool,
}

/// One line of a sentence.
#[derive(Clone, Debug)]
pub(crate) struct Line {
    pub rows: i32,
    pub runs: Vec<Run>,
}

/// A word: the fragments of pieces that no space is between, such as a
/// name and the question mark after it.
struct Word<'a> {
    spaced: bool,
    fragments: Vec<(usize, &'a str)>,
}

/// The words of `pieces`.
fn words<'a>(pieces: &[Piece<'a>]) -> Vec<Word<'a>> {
    let mut words: Vec<Word<'a>> = Vec::new();
    let mut spaced = false;
    for (index, piece) in pieces.iter().enumerate() {
        for (at, fragment) in piece.text.split(char::is_whitespace).enumerate() {
            spaced |= at > 0;
            if fragment.is_empty() {
                continue;
            }
            match words.last_mut() {
                Some(word) if !spaced => word.fragments.push((index, fragment)),
                _ => words.push(Word { spaced, fragments: vec![(index, fragment)] }),
            }
            spaced = false;
        }
    }
    words
}

/// The lines being filled.
struct Flow<'a, 'p> {
    letters: &'a dyn Letters,
    pieces: &'a [Piece<'p>],
    room: i32,
    done: Vec<Line>,
    line: Vec<Run>,
}

impl Flow<'_, '_> {
    /// Where the line ends.
    fn end(line: &[Run]) -> i32 {
        line.last().map_or(0, |run| run.x + run.width)
    }

    /// Writes `text` of the piece `piece` after what `line` holds, with
    /// a space before it if `spaced`.
    fn append(&self, line: &mut Vec<Run>, piece: usize, text: &str, spaced: bool) {
        let look = self.pieces[piece];
        let gap = if spaced && !line.is_empty() { " " } else { "" };
        if let Some(last) = line.last_mut()
            && last.piece == piece
        {
            last.text.push_str(gap);
            last.text.push_str(text);
            last.width = self.letters.width(last.face, &last.text);
            return;
        }
        let space = if gap.is_empty() { 0 } else { self.letters.width(look.face, gap) };
        line.push(Run {
            piece,
            x: Flow::end(line) + space,
            width: self.letters.width(look.face, text),
            text: text.to_owned(),
            face: look.face,
            color: look.color,
            underline: look.underline,
        });
    }

    /// Ends the line, if it holds anything.
    fn turn(&mut self) {
        if self.line.is_empty() {
            return;
        }
        let runs = core::mem::take(&mut self.line);
        let rows = runs.iter().map(|run| self.letters.rows(run.face)).max().unwrap_or(0);
        self.done.push(Line { rows, runs });
    }

    /// Puts a word after the line's, or on a line of its own where it
    /// does not fit there, or over as many lines as it needs.
    fn word(&mut self, word: &Word<'_>) {
        let mut with = self.line.clone();
        for (at, (piece, text)) in word.fragments.iter().enumerate() {
            self.append(&mut with, *piece, text, at == 0 && word.spaced);
        }
        if Flow::end(&with) <= self.room {
            self.line = with;
            return;
        }
        self.turn();
        let mut alone = Vec::new();
        for (piece, text) in &word.fragments {
            self.append(&mut alone, *piece, text, false);
        }
        if Flow::end(&alone) <= self.room {
            self.line = alone;
            return;
        }
        for (piece, text) in &word.fragments {
            self.anywhere(*piece, text);
        }
    }

    /// Writes `text` after the line's, breaking it wherever a line is
    /// full.
    fn anywhere(&mut self, piece: usize, mut text: &str) {
        let face = self.pieces[piece].face;
        while !text.is_empty() {
            let left = self.room - Flow::end(&self.line);
            let mut fits = prefix(self.letters, face, left, text);
            if fits == 0 {
                if !self.line.is_empty() {
                    self.turn();
                    continue;
                }
                // A line too narrow for any letter still takes one.
                fits = text.chars().next().map_or(text.len(), char::len_utf8);
            }
            let mut line = core::mem::take(&mut self.line);
            self.append(&mut line, piece, &text[..fits], false);
            self.line = line;
            text = &text[fits..];
            if !text.is_empty() {
                self.turn();
            }
        }
    }
}

/// How many bytes of the start of `text` fit in `room` in `face`. Long
/// text is measured only about as far as the room reaches.
fn prefix(letters: &dyn Letters, face: Face, room: i32, text: &str) -> usize {
    let end = |count: usize| text.char_indices().nth(count).map_or(text.len(), |(at, _)| at);
    let fits = |count: usize| letters.width(face, &text[..end(count)]) <= room;
    let (mut under, mut over) = (0, PROBE);
    while fits(over) {
        if end(over) == text.len() {
            return text.len();
        }
        (under, over) = (over, over * 2);
    }
    while over - under > 1 {
        let half = under.midpoint(over);
        if fits(half) {
            under = half;
        } else {
            over = half;
        }
    }
    end(under)
}

/// The lines of the sentence `pieces` in a room `room` wide, wrapped at
/// its words.
pub(crate) fn wrapped(letters: &dyn Letters, room: i32, pieces: &[Piece<'_>]) -> Vec<Line> {
    let mut flow = Flow { letters, pieces, room, done: Vec::new(), line: Vec::new() };
    for word in words(pieces) {
        flow.word(&word);
    }
    flow.turn();
    flow.done
}

/// The lines of an address in a room `room` wide: each line is as full
/// as it can be.
pub(super) fn filled(letters: &dyn Letters, room: i32, pieces: &[Piece<'_>]) -> Vec<Line> {
    let mut flow = Flow { letters, pieces, room, done: Vec::new(), line: Vec::new() };
    for (index, piece) in pieces.iter().enumerate() {
        flow.anywhere(index, piece.text);
    }
    flow.turn();
    flow.done
}
