// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the capsules bring.

use dukui::Random;
use serde::{Deserialize, Serialize};

use super::STEPS;

/// What a capsule brings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Power {
    /// Two bolts side by side for 20 seconds.
    Twin,
    /// Three bolts in a fan for 15 seconds.
    Fan,
    /// Four volleys in the air instead of two, one after the other sooner,
    /// for 20 seconds.
    Rapid,
    /// Takes the next hit in place of the ship, until the stage ends.
    Shield,
    /// One more ship.
    Life,
}

impl Power {
    /// The steps it lasts, for those that run out.
    pub(crate) fn steps(self) -> Option<u16> {
        match self {
            Power::Twin | Power::Rapid => Some((20 * STEPS) as u16),
            Power::Fan => Some((15 * STEPS) as u16),
            Power::Shield | Power::Life => None,
        }
    }

    /// One by chance, weighted toward those that help to fire. A Life comes
    /// only when there is room for one more ship.
    pub(crate) fn by_chance(random: &mut Random, room: bool) -> Power {
        match random.below(if room { 100 } else { 92 }) {
            0..30 => Power::Twin,
            30..55 => Power::Rapid,
            55..75 => Power::Fan,
            75..92 => Power::Shield,
            _ => Power::Life,
        }
    }
}

/// The powers the ship has now: the steps left of each, and the shield.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Powers {
    pub(crate) twin: u16,
    pub(crate) fan: u16,
    pub(crate) rapid: u16,
    pub(crate) shield: bool,
}

impl Powers {
    /// Takes a power that lasts; Twin and Fan take each other's place.
    pub(crate) fn take(&mut self, power: Power) {
        let steps = power.steps().unwrap_or(0);
        match power {
            Power::Twin => (self.twin, self.fan) = (steps, 0),
            Power::Fan => (self.twin, self.fan) = (0, steps),
            Power::Rapid => self.rapid = steps,
            Power::Shield => self.shield = true,
            Power::Life => {}
        }
    }

    /// Counts a step, and answers which power is over with it.
    pub(crate) fn wear(&mut self) -> impl Iterator<Item = Power> + use<> {
        let mut over = [None; 3];
        let timed = [
            (&mut self.twin, Power::Twin),
            (&mut self.fan, Power::Fan),
            (&mut self.rapid, Power::Rapid),
        ];
        for (over, (left, power)) in over.iter_mut().zip(timed) {
            if *left == 1 {
                *over = Some(power);
            }
            *left = left.saturating_sub(1);
        }
        over.into_iter().flatten()
    }

    /// Those that run out, with the steps left.
    pub(crate) fn timed(self) -> impl Iterator<Item = (Power, u16)> {
        let all = [(Power::Twin, self.twin), (Power::Fan, self.fan), (Power::Rapid, self.rapid)];
        all.into_iter().filter(|(_, left)| *left > 0)
    }

    /// Whether a kept one is one there can be.
    pub(crate) fn sound(self) -> bool {
        (self.twin == 0 || self.fan == 0)
            && self.timed().all(|(power, left)| power.steps().is_some_and(|steps| left <= steps))
    }
}
