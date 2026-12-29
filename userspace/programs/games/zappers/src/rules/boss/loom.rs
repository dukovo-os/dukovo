// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Loom: a shuttle runs along a frame, the only part that can be hit,
//! and threads fall from it, each a row of shots with one gap that is marked
//! before. From half its strength on it runs faster and sends pairs of Darts.

use super::Fight;
use crate::rules::place::Place;
use crate::rules::shot::WARNING;
use crate::rules::sky::Sky;

/// How far the shuttle runs to each side of the middle.
const RUNS: i32 = 176 * Place::UNIT;

impl Fight {
    pub(super) fn weave(&mut self, sky: &mut Sky<'_>) {
        let weak = self.pieces[0].left * 2 <= self.pieces[0].of;
        let by = sky.press.pace(if weak { 190 } else { 120 });
        self.shuttle += if self.to_right { by } else { -by };
        if self.shuttle.abs() >= RUNS {
            self.to_right = self.shuttle < 0;
            self.shuttle = self.shuttle.clamp(-RUNS, RUNS);
        }
        self.weave_threads(sky.press.between_attacks(26), sky);
        if weak && self.darts == 0 {
            self.darts = 2;
            self.next_dart = (sky.press.between_attacks(60) as u16).max(WARNING);
        }
    }
}
