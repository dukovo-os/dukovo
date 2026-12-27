// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Lantern: two pods fire at the ship in turn while it drifts. With both
//! gone its lamp opens and sends slow rings of eight shots, each ring turned
//! a little from the last.

use super::{Fight, Part};
use crate::rules::MIDDLE;
use crate::rules::sky::Sky;

impl Fight {
    pub(super) fn light(&mut self, sky: &mut Sky<'_>) {
        let pause = sky.press.between_attacks(26);
        for (number, first) in [(0, pause / 2), (1, pause)] {
            if let Some(from) = self.fires(number, first, pause, sky) {
                fire_pair(sky, from);
            }
        }
        if self.is_gone(Part::LeftPod) && self.is_gone(Part::RightPod) {
            let pause = sky.press.between_attacks(14);
            if let Some(from) = self.fires(2, pause, pause, sky) {
                sky.fire_ring(from, self.next_ring());
            }
        }
    }
}

/// Fires two shots, one at the ship and one beside it toward the middle of
/// the field, where there is more room to go.
pub(super) fn fire_pair(sky: &mut Sky<'_>, from: crate::rules::Place) {
    let Some(ship) = sky.ship else { return };
    sky.fire_at_ship(from, &[0, if ship.x < MIDDLE { 11 } else { -11 }]);
}
