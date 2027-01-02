// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which line of a change became which.

use crate::compare::Change;
use crate::lines::{Lines, is_space};
use crate::words::{self, Kind};

/// Two lines are one line that changed if this share of their letters, of
/// 1000, is in words that both have.
const LIKE: u32 = 500;

/// The pairs of lines weighed in one change, and so the time it takes. In a
/// larger change each line is held against the next [`AHEAD`] ones alone.
const WEIGHED_MAX: usize = 40_000;

/// How far ahead a line is looked for in a change of many lines.
const AHEAD: usize = 16;

/// The bytes read of a line to tell which one it is like.
const READ_MAX: usize = 2048;

/// Pairs the lines that a change took out with those it put in, each with the
/// one it is most like, in order from top to bottom: a line of the old text
/// and a line of the new one, whose words are then worth comparing. A line
/// that is like none has no pair.
#[must_use]
pub fn pairs(change: &Change, old: &Lines<'_>, new: &Lines<'_>) -> Vec<(u32, u32)> {
    let read = |lines: &Lines<'_>, range: &std::ops::Range<u32>| -> Vec<Contents> {
        lines.iter(range.clone()).map(Contents::of).collect()
    };
    let (from, to) = (read(old, &change.old), read(new, &change.new));
    let found = if from.len() * to.len() <= WEIGHED_MAX {
        best_pairs(&from, &to)
    } else {
        quick_pairs(&from, &to)
    };
    found
        .into_iter()
        .map(|(old, new)| (change.old.start + old as u32, change.new.start + new as u32))
        .collect()
}

/// The words of a line, by a number made of each, with their lengths.
struct Contents {
    words: Vec<(u64, u32)>,
    weight: u32,
}

impl Contents {
    fn of(line: &[u8]) -> Self {
        let text = String::from_utf8_lossy(&line[..line.len().min(READ_MAX)]);
        let mut words: Vec<(u64, u32)> = words::pieces(&text)
            .into_iter()
            .filter(|piece| piece.kind != Kind::Space)
            .map(|piece| {
                (number_of(&text.as_bytes()[piece.range.clone()]), piece.range.len() as u32)
            })
            .collect();
        words.sort_unstable();
        let weight = words.iter().map(|(_, length)| length).sum();
        Self { words, weight }
    }

    /// How much two lines are alike, up to 1000.
    fn likeness(&self, other: &Self) -> u32 {
        let whole = self.weight + other.weight;
        if whole == 0 {
            return 1000;
        }
        let (mut shared, mut mine, mut theirs) = (0, 0, 0);
        while let (Some(a), Some(b)) = (self.words.get(mine), other.words.get(theirs)) {
            match a.cmp(b) {
                std::cmp::Ordering::Equal => {
                    shared += a.1;
                    (mine, theirs) = (mine + 1, theirs + 1);
                }
                std::cmp::Ordering::Less => mine += 1,
                std::cmp::Ordering::Greater => theirs += 1,
            }
        }
        2000 * shared / whole
    }
}

/// FNV-1a. Two words with one number would make two lines look more alike
/// than they are, which does no harm.
pub(crate) fn number_of(word: &[u8]) -> u64 {
    word.iter().filter(|byte| !is_space(**byte)).fold(0xcbf2_9ce4_8422_2325, |number, byte| {
        (number ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The pairs, in order, whose likenesses sum to the most.
fn best_pairs(from: &[Contents], to: &[Contents]) -> Vec<(usize, usize)> {
    let width = to.len() + 1;
    // The best sum for the lines from each place on.
    let mut sums = vec![0_u32; (from.len() + 1) * width];
    let mut likenesses = vec![0_u32; from.len() * to.len()];
    for old in (0..from.len()).rev() {
        for new in (0..to.len()).rev() {
            let like = from[old].likeness(&to[new]);
            likenesses[old * to.len() + new] = like;
            let apart = sums[(old + 1) * width + new].max(sums[old * width + new + 1]);
            let paired = if like >= LIKE { like + sums[(old + 1) * width + new + 1] } else { 0 };
            sums[old * width + new] = apart.max(paired);
        }
    }
    let mut pairs = Vec::new();
    let (mut old, mut new) = (0, 0);
    while old < from.len() && new < to.len() {
        let like = likenesses[old * to.len() + new];
        let sum = sums[old * width + new];
        if like >= LIKE && sum == like + sums[(old + 1) * width + new + 1] {
            pairs.push((old, new));
            (old, new) = (old + 1, new + 1);
        } else if sum == sums[(old + 1) * width + new] {
            old += 1;
        } else {
            new += 1;
        }
    }
    pairs
}

fn quick_pairs(from: &[Contents], to: &[Contents]) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    let mut next = 0;
    for (old, line) in from.iter().enumerate() {
        let ahead = next..to.len().min(next + AHEAD);
        if let Some(new) = ahead.into_iter().find(|new| line.likeness(&to[*new]) >= LIKE) {
            pairs.push((old, new));
            next = new + 1;
        }
    }
    pairs
}
