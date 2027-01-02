// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A set of lines of two versions.

use std::ops::Range;

use serde_json::{Value as Json, json};

use super::{Side, VersionPart, Versions};
use crate::TickState;
use crate::recording::kept::{Own, Unkept, list};

/// A set of lines of two versions, each by its side and its number, counted
/// from 0: the lines that are ticked in a [`diff_editor`](crate::diff_editor),
/// which the app keeps, and those that a command of it ticks.
///
/// It holds ranges, so a set of every line of a long text is as small as one
/// of a single line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VersionLines {
    /// Apart from each other, from top to bottom.
    old: Vec<Range<usize>>,
    /// As `old`.
    new: Vec<Range<usize>>,
}

impl VersionLines {
    /// A set of no lines.
    #[must_use]
    pub fn new() -> VersionLines {
        VersionLines::default()
    }

    /// Every line that changed.
    #[must_use]
    pub fn all_changed(versions: &Versions) -> VersionLines {
        let mut lines = VersionLines::new();
        for change in versions.changes() {
            lines.add(Side::Old, change.old.clone());
            lines.add(Side::New, change.new.clone());
        }
        lines
    }

    /// Whether the set holds no line.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.old.is_empty() && self.new.is_empty()
    }

    /// How many lines the set holds, of both sides together.
    #[must_use]
    pub fn len(&self) -> usize {
        self.old.iter().chain(&self.new).map(Range::len).fold(0, usize::saturating_add)
    }

    /// The lines of a side, as ranges from top to bottom that do not touch.
    #[must_use]
    pub fn ranges(&self, side: Side) -> &[Range<usize>] {
        match side {
            Side::Old => &self.old,
            Side::New => &self.new,
        }
    }

    /// Whether the set holds a line.
    #[must_use]
    pub fn contains(&self, side: Side, line: usize) -> bool {
        let ranges = self.ranges(side);
        let at = ranges.partition_point(|range| range.end <= line);
        ranges.get(at).is_some_and(|range| range.start <= line)
    }

    /// Takes in lines of a side.
    pub fn add(&mut self, side: Side, lines: Range<usize>) {
        if lines.is_empty() {
            return;
        }
        let ranges = self.ranges_mut(side);
        // Those that touch the lines become one range with them.
        let from = ranges.partition_point(|range| range.end < lines.start);
        let to = ranges.partition_point(|range| range.start <= lines.end);
        let mut whole = lines;
        if from < to {
            whole.start = whole.start.min(ranges[from].start);
            whole.end = whole.end.max(ranges[to - 1].end);
        }
        ranges.splice(from..to, [whole]);
    }

    /// Takes out lines of a side.
    pub fn remove(&mut self, side: Side, lines: Range<usize>) {
        if lines.is_empty() {
            return;
        }
        let ranges = self.ranges_mut(side);
        let from = ranges.partition_point(|range| range.end <= lines.start);
        let to = ranges.partition_point(|range| range.start < lines.end);
        if from >= to {
            return;
        }
        let (above, below) = (ranges[from].start..lines.start, lines.end..ranges[to - 1].end);
        ranges.splice(from..to, [above, below].into_iter().filter(|left| !left.is_empty()));
    }

    /// Takes in the lines of another set, or takes them out: what an app does
    /// with the command of a [`diff_editor`](crate::diff_editor) whose lines
    /// can be ticked.
    pub fn set(&mut self, lines: &VersionLines, on: bool) {
        for side in [Side::Old, Side::New] {
            for range in lines.ranges(side) {
                if on {
                    self.add(side, range.clone());
                } else {
                    self.remove(side, range.clone());
                }
            }
        }
    }

    /// How many of the changed lines of a part are in the set.
    #[must_use]
    pub fn of_part(&self, versions: &Versions, part: &VersionPart) -> TickState {
        let (mut some, mut all) = (false, true);
        for change in versions.changes().get(part.changes.clone()).unwrap_or_default() {
            for (side, lines) in [(Side::Old, &change.old), (Side::New, &change.new)] {
                if lines.is_empty() {
                    continue;
                }
                let ranges = self.ranges(side);
                let at = ranges.partition_point(|range| range.end <= lines.start);
                let first = ranges.get(at);
                some |= first.is_some_and(|range| range.start < lines.end);
                all &=
                    first.is_some_and(|range| range.start <= lines.start && range.end >= lines.end);
            }
        }
        match (some, all) {
            (false, _) => TickState::Off,
            (true, false) => TickState::Partly,
            (true, true) => TickState::On,
        }
    }

    fn ranges_mut(&mut self, side: Side) -> &mut Vec<Range<usize>> {
        match side {
            Side::Old => &mut self.old,
            Side::New => &mut self.new,
        }
    }
}

impl Own for VersionLines {
    fn keep(&self) -> Result<Json, Unkept> {
        let written = |side| self.ranges(side).iter().map(Own::keep).collect::<Result<Json, _>>();
        Ok(json!({ "old": written(Side::Old)?, "new": written(Side::New)? }))
    }

    /// The ranges are put in one by one, so that a recording from outside
    /// cannot make a set whose ranges cross.
    fn back(from: &Json) -> Option<VersionLines> {
        let mut lines = VersionLines::new();
        for (side, name) in [(Side::Old, "old"), (Side::New, "new")] {
            for range in list(from.get(name)?, Range::back)? {
                lines.add(side, range);
            }
        }
        Some(lines)
    }
}
