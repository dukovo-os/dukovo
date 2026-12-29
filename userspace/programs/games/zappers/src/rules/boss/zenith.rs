// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Zenith: what the other three taught, one after the other. First its
//! two wings fire pairs in turn, then its crossbar lays threads, then its
//! core fires threes and rings by turns from behind two plates that circle
//! faster the weaker it is. A short wave of Darts comes between them.

use super::lantern::fire_pair;
use super::orrery::a_second;
use super::{Fight, Part, Ring, Turn};
use crate::rules::sky::Sky;

/// The Darts of the wave between two parts.
pub(super) const WAVE: u8 = 5;
/// How fast the plates circle at first and at the end, in degrees a second.
const CIRCLES: (u32, u32) = (40, 90);

/// The plates round the core, as a ring with two gaps.
pub(super) fn plates() -> Vec<Ring> {
    vec![Ring::new(44, 2, 84, Turn::default())]
}

impl Fight {
    pub(super) fn press_on(&mut self, sky: &mut Sky<'_>) {
        let pause = sky.press.between_attacks(24);
        for (number, first) in [(0, pause / 2), (1, pause)] {
            if let Some(from) = self.fires(number, first, pause, sky) {
                fire_pair(sky, from);
            }
        }
        let open = |fight: &Fight, number: usize| fight.is_open(&fight.pieces[number]);
        if open(self, 2) {
            self.weave_threads(sky.press.between_attacks(25), sky);
        }
        let core = self.pieces[3];
        // It circles at its slowest until its turn comes.
        let gone = u32::from(core.of - core.left) * (CIRCLES.1 - CIRCLES.0) / u32::from(core.of);
        self.rings[0].by = a_second((CIRCLES.0 + gone) as i32);
        if open(self, 3) && self.is_gone(Part::Crossbar) {
            let pause = sky.press.between_attacks(16);
            if let Some(from) = self.fires(3, pause, pause, sky) {
                let is_three = self.turns.is_multiple_of(2);
                let turned = self.next_ring();
                if is_three {
                    sky.fire_at_ship(from, &[-14, 0, 14]);
                } else {
                    sky.fire_ring(from, turned);
                }
            }
        }
    }
}
