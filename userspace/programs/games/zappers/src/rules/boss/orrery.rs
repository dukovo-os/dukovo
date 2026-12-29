// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Orrery: three rings turn round its core, one against the others, and
//! the core can be hit where three gaps line up, about once in 2.5 seconds.
//! It fires three shots through as the way opens, for which it brightens half
//! a second before, and then rests for a while. A moon rides on each ring and
//! fires by itself; with its moon gone a ring turns on until a gap is at its
//! foot and stands there.

use super::{Fight, Part, Ring, Turn};
use crate::rules::STEPS;
use crate::rules::place::Place;
use crate::rules::shot::{Gun, WARNING};
use crate::rules::sky::Sky;

/// The gaps of each ring, and how wide they are in degrees.
const GAPS: u8 = 3;
const WIDE: u8 = 56;

/// A turn of so many degrees a second, for one step.
pub(super) const fn a_second(degrees: i32) -> Turn {
    // The low 32 bits are the turn, whichever way it goes.
    Turn((((degrees as i64) << 32) / (360 * STEPS as i64)) as u32)
}

pub(super) fn rings() -> Vec<Ring> {
    let ring = |radius, by| Ring::new(radius, GAPS, WIDE, a_second(by));
    vec![ring(92, 20), ring(68, -31), ring(46, 47)]
}

impl Fight {
    pub(super) fn circle(&mut self, sky: &mut Sky<'_>) {
        let pause = sky.press.between_attacks(60);
        for number in 0..3 {
            let first = pause * (number as u32 + 1) / 3;
            if let Some(from) = self.fires(number, first, pause, sky) {
                sky.fire_at_ship(from, &[0]);
            }
        }
        self.fire_core(sky);
    }

    /// Fires from the core as the way to it opens, or once it has rested when
    /// all rings stand and the way stays open.
    fn fire_core(&mut self, sky: &mut Sky<'_>) {
        if sky.ship.is_none() {
            return;
        }
        let warning = u32::from(WARNING);
        let opens = !self.is_way_open(warning - 1) && self.is_way_open(warning);
        let stands = self.rings.iter().all(|ring| ring.stands);
        let Some(core) = self.pieces.iter_mut().find(|piece| piece.part == Part::Core) else {
            return;
        };
        self.rests = self.rests.saturating_sub(1);
        if core.gun.is_set() {
            if core.gun.fires() {
                sky.fire_at_ship(core.place, &[-14, 0, 14]);
                self.rests = sky.press.between_attacks(24) as u16;
            }
        } else if self.rests == 0 && (opens || stands) {
            core.gun = Gun::in_steps(WARNING);
        }
    }

    /// Whether a bolt that goes straight up reaches the core from somewhere
    /// below it, in so many `steps`.
    pub(crate) fn is_way_open(&self, steps: u32) -> bool {
        (-5..=5).any(|at| self.lets_in(at * 4 * Place::UNIT, steps))
    }

    /// Whether every ring lets a bolt in that goes straight up `aside` of the
    /// core's middle, in so many `steps`.
    pub(crate) fn lets_in(&self, aside: i32, steps: u32) -> bool {
        self.rings.iter().all(|ring| ring.lets_in(aside, steps))
    }
}
