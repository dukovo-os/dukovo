// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! ACPI video's brightness levels (ACPI 6.5, section B.6.2, `_BCL`,
//! `_BCM` and `_BQC`).
//!
//! `_BCL` returns a package of integers: the level to use on AC power
//! and the one for battery power, then the levels the panel has, in any
//! order and often with repeats. The levels the kernel shows are those
//! after the first two, sorted and without repeats, as Linux's
//! `acpi_video_get_levels` makes them; the brightness the kernel shows
//! is an index into them.
//!
//! `_BQC` answers the current level. Some firmware answers the level's
//! index in `_BCL` instead, counted from the first entry after the two
//! and in the firmware's own order, repeats and all, as Linux reads it;
//! or the same value whatever `_BCM` set. Linux
//! tells them apart once, at start (`acpi_video_bqc_quirk`): it sets a
//! level and reads `_BQC` back. [`Levels::test_level`] picks that level
//! and [`Levels::answer_for`] reads the result.

/// The most levels kept. Percentages are 101 at most; a firmware that
/// lists more distinct values has none the kernel can use.
pub const LEVELS_MAX: usize = 128;

/// The entries of `_BCL` that are not levels: AC power's and battery
/// power's.
const NOT_LEVELS: usize = 2;

/// A panel's levels, sorted from dimmest to brightest, each once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Levels {
    levels: [u16; LEVELS_MAX],
    count: usize,
    /// For each of `_BCL`'s levels in the firmware's order, the first
    /// [`LEVELS_MAX`] of them, its index in `levels`: what an index that
    /// `_BQC` answers counts in.
    listed: [u8; LEVELS_MAX],
    listed_count: usize,
}

/// What `_BQC` answers for the level `_BCM` last set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The level itself, as ACPI says.
    Level,
    /// The level's place in `_BCL`, after its first two entries.
    Index,
}

impl Levels {
    /// The levels of `_BCL`'s entries, in order: `None` for an entry that
    /// is not an integer. Entries that are not integers, or not below
    /// 65536, are left out. `None` if the list has more distinct levels
    /// than [`LEVELS_MAX`].
    pub fn from_list(entries: impl Iterator<Item = Option<u64>>) -> Option<Levels> {
        let mut levels =
            Levels { levels: [0; LEVELS_MAX], count: 0, listed: [0; LEVELS_MAX], listed_count: 0 };
        let mut listed = [0u16; LEVELS_MAX];
        for entry in entries.skip(NOT_LEVELS) {
            let Some(level) = entry.and_then(|value| u16::try_from(value).ok()) else { continue };
            if let Some(slot) = listed.get_mut(levels.listed_count) {
                *slot = level;
                levels.listed_count += 1;
            }
            // The place that keeps them sorted; a repeat is already there.
            let Err(place) = levels.as_slice().binary_search(&level) else { continue };
            if levels.count == LEVELS_MAX {
                return None;
            }
            levels.levels.copy_within(place..levels.count, place + 1);
            levels.levels[place] = level;
            levels.count += 1;
        }
        for (at, &level) in listed[..levels.listed_count].iter().enumerate() {
            // Every level listed is among the sorted ones, of which there
            // are at most LEVELS_MAX, 128.
            let index = levels.as_slice().binary_search(&level).ok()?;
            levels.listed[at] = u8::try_from(index).ok()?;
        }
        Some(levels)
    }

    /// Where the level at `index` first is in `_BCL`, after its first two
    /// entries.
    fn listed_at(&self, index: usize) -> Option<u64> {
        let at = self.listed[..self.listed_count].iter().position(|&i| usize::from(i) == index)?;
        u64::try_from(at).ok()
    }

    /// The levels, dimmest first.
    pub fn as_slice(&self) -> &[u16] {
        &self.levels[..self.count]
    }

    /// How many there are.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Whether there are enough to dim a panel by: two or more.
    pub fn is_usable(&self) -> bool {
        self.count >= 2
    }

    /// The level at `index`.
    pub fn level_at(&self, index: usize) -> Option<u16> {
        self.as_slice().get(index).copied()
    }

    /// The index of the level `level` exactly.
    pub fn index_of(&self, level: u64) -> Option<usize> {
        let level = u16::try_from(level).ok()?;
        self.as_slice().binary_search(&level).ok()
    }

    /// The index of the level nearest `level`, the lower one when two are
    /// as near: a firmware may set a level its own list does not hold.
    pub fn nearest_index(&self, level: u64) -> Option<usize> {
        let level = u64::from(u16::try_from(level).unwrap_or(u16::MAX));
        let (index, _) = self
            .as_slice()
            .iter()
            .enumerate()
            .min_by_key(|&(_, &have)| u64::from(have).abs_diff(level))?;
        Some(index)
    }

    /// The level to set for the check of what `_BQC` answers, given
    /// `before`, what `_BQC` answered first: the brightest, unless
    /// `before` is that level or its place in `_BCL`, which a second
    /// answer could not be told from; then the dimmest. `None` if there
    /// are fewer than two levels.
    pub fn test_level(&self, before: u64) -> Option<u16> {
        if !self.is_usable() {
            return None;
        }
        let brightest = self.count - 1;
        let level = self.level_at(brightest)?;
        if before == u64::from(level) || Some(before) == self.listed_at(brightest) {
            self.level_at(0)
        } else {
            Some(level)
        }
    }

    /// What `_BQC` answers, from `after`, its answer once `_BCM` set
    /// `test` (a level from [`Levels::test_level`]): the level, its
    /// place in `_BCL`, or `None` when it is neither, so that `_BQC` does
    /// not follow `_BCM`. A value that is both, as the level 3 at place 3,
    /// is taken for the level: the two agree for the one that was set.
    pub fn answer_for(&self, test: u16, after: u64) -> Option<Answer> {
        if after == u64::from(test) {
            return Some(Answer::Level);
        }
        let index = self.index_of(u64::from(test))?;
        (Some(after) == self.listed_at(index)).then_some(Answer::Index)
    }

    /// The index `_BQC`'s `answer` stands for, `how` it answers: the
    /// nearest level's index for a level; for a place in `_BCL`, the index
    /// of the level there. `None` for a place past the levels listed.
    pub fn index_from_answer(&self, how: Answer, answer: u64) -> Option<usize> {
        match how {
            Answer::Level => self.nearest_index(answer),
            Answer::Index => {
                let at = usize::try_from(answer).ok()?;
                self.listed[..self.listed_count].get(at).map(|&index| usize::from(index))
            }
        }
    }
}
