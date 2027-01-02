// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Blocks that were taken out at one place and put in at another.

use std::ops::Range;

use imara_diff::Interner;

use crate::compare::Change;
use crate::lines::{Lines, has_letters, indent_of, is_blank, is_space};

/// A block of fewer lines counts only if it holds [`LETTERS_LEAST`].
const LINES_LEAST: usize = 3;

/// The lines of a block that hold a letter or a digit: three closing brackets
/// one below the other are no block.
const WITH_LETTERS_LEAST: usize = 2;

/// The letters and signs of a short block that is no chance.
const LETTERS_LEAST: usize = 40;

/// The old places tried for one line of the new text. A line found more often
/// says little about where a block came from.
const PLACES_MAX: usize = 32;

/// A block of lines that is at another place now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    /// Where it was in the old text.
    pub old: Range<u32>,
    /// Where it is in the new text.
    pub new: Range<u32>,
    /// Whether its lines got another indent on the way.
    pub reindented: bool,
}

/// How the indent of a whole block changed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shift<'a> {
    Same,
    Added(&'a [u8]),
    Removed(&'a [u8]),
}

impl<'a> Shift<'a> {
    fn between(old: &'a [u8], new: &'a [u8]) -> Option<Self> {
        let (old, new) = (indent_of(old), indent_of(new));
        if old == new {
            return Some(Self::Same);
        }
        new.strip_suffix(old).map(Self::Added).or_else(|| old.strip_suffix(new).map(Self::Removed))
    }
}

/// Finds the blocks that `changes` took out of the old text at one place and
/// put into the new one at another: at least three lines that are not signs
/// alone, or 40 letters and signs that are not spaces. A block whose lines all
/// got the same indent more or less is found too. They come in the order of
/// the new text, and no line is in two of them.
#[must_use]
pub fn moved(changes: &[Change], old: &Lines<'_>, new: &Lines<'_>) -> Vec<Moved> {
    let mut numbers = Interner::new(0);
    let mut places: Vec<Vec<(usize, u32)>> = Vec::new();
    for (at, change) in changes.iter().enumerate() {
        for line in change.old.clone() {
            let number = numbers.intern(content(old.line(line))).0 as usize;
            if number == places.len() {
                places.push(Vec::new());
            }
            if places[number].len() < PLACES_MAX {
                places[number].push((at, line));
            }
        }
    }
    let mut search = Search { changes, old, new, gone: vec![false; old.len() as usize] };
    let mut moved = Vec::new();
    for (at, change) in changes.iter().enumerate() {
        let mut line = change.new.start;
        while line < change.new.end {
            let text = new.line(line);
            let number = numbers.intern(content(text)).0 as usize;
            let found = match places.get(number) {
                Some(places) if !is_blank(text) => search.longest(places, at, line),
                _ => None,
            };
            line = found.as_ref().map_or(line + 1, |block| block.new.end);
            moved.extend(found);
        }
    }
    moved
}

/// A line without the spaces around it.
fn content(line: &[u8]) -> &[u8] {
    let Some(start) = line.iter().position(|byte| !is_space(*byte)) else { return b"" };
    let end = line.iter().rposition(|byte| !is_space(*byte)).map_or(start, |last| last + 1);
    &line[start..end]
}

struct Search<'a> {
    changes: &'a [Change],
    old: &'a Lines<'a>,
    new: &'a Lines<'a>,
    /// The old lines that are in a block already.
    gone: Vec<bool>,
}

impl Search<'_> {
    fn longest(&mut self, places: &[(usize, u32)], change: usize, line: u32) -> Option<Moved> {
        let best = places
            .iter()
            .filter(|(from, _)| *from != change)
            .filter_map(|(from, start)| self.block(*from, *start, change, line))
            .max_by_key(|block| (block.new.len(), std::cmp::Reverse(block.old.start)))?;
        if !self.is_no_chance(&best.new) {
            return None;
        }
        self.gone[best.old.start as usize..best.old.end as usize].fill(true);
        Some(best)
    }

    /// The block of equal lines from a place in each text on.
    fn block(&self, from: usize, old: u32, to: usize, new: u32) -> Option<Moved> {
        let shift = Shift::between(self.old.line(old), self.new.line(new))?;
        let most = (self.changes[from].old.end - old).min(self.changes[to].new.end - new);
        let mut length = 0;
        for at in 0..most {
            let (before, after) = (self.old.line(old + at), self.new.line(new + at));
            let blank = is_blank(before) && is_blank(after);
            let same = content(before) == content(after)
                && (blank || Shift::between(before, after) == Some(shift));
            if self.gone[(old + at) as usize] || !same {
                break;
            }
            if !blank {
                length = at + 1;
            }
        }
        (length > 0).then(|| Moved {
            old: old..old + length,
            new: new..new + length,
            reindented: shift != Shift::Same,
        })
    }

    fn is_no_chance(&self, block: &Range<u32>) -> bool {
        let count = |keep: fn(&&[u8]) -> bool| self.new.iter(block.clone()).filter(keep).count();
        let letters = || self.new.text(block.clone()).iter().filter(|byte| !is_space(**byte));
        count(|line| !is_blank(line)) >= LINES_LEAST
            && count(|line| has_letters(line)) >= WITH_LETTERS_LEAST
            || letters().count() >= LETTERS_LEAST
    }
}
