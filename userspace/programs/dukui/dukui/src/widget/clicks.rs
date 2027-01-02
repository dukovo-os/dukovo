// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Counts presses on one place: a click, a double click, a triple click.

use crate::layout::Point;

/// How long after a press a second one on the same place is a double
/// click, in the microseconds of a pointer event's time.
const LONGEST: u64 = 500_000;

/// How far a second press may be from the first, in logical pixels.
const REACH: f64 = 4.0;

/// A run of presses on one place.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Clicks {
    at: Point,
    time: u64,
    count: u8,
}

impl Clicks {
    /// Counts the press at `at` at `time`: 1, 2 or 3, and then 1 again.
    pub(crate) fn press(&mut self, at: Point, time: u64) -> u8 {
        let near = (at.x - self.at.x).abs() <= REACH && (at.y - self.at.y).abs() <= REACH;
        let soon = time.saturating_sub(self.time) <= LONGEST;
        self.count = if self.count > 0 && near && soon { self.count % 3 + 1 } else { 1 };
        self.at = at;
        self.time = time;
        self.count
    }
}
