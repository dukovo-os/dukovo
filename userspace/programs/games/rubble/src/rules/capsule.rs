// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Capsules, and the powers that are in them.

use dukui::{CommandArg, Random};
use serde::{Deserialize, Serialize};

use super::ball::Paddle;
use super::field::{BRICK_WIDTH, CAPSULE_HEIGHT, CAPSULE_WIDTH, HEIGHT, Point, UNIT, WIDTH};
use super::game::STEPS;
use crate::walls::Material;

/// The capsules that fall at once at most.
pub(super) const MOST_CAPSULES: usize = 2;
/// The points of a capsule that is caught.
pub(super) const CAPSULE_POINTS: u32 = 50;
/// How far a capsule falls in a step.
const FALLS: i32 = 140 * UNIT / STEPS as i32;

/// What a capsule brings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, CommandArg)]
pub enum Power {
    /// The paddle is half again as wide for 20 seconds.
    Wide,
    /// The balls fly at 70 percent of their speed for 15 seconds.
    Easy,
    /// Each ball becomes three.
    Triple,
    /// The paddle holds each ball it touches for 20 seconds.
    Catch,
    /// One life more.
    Life,
}

impl Power {
    /// The steps it lasts; none for one that is done at once.
    pub(super) fn steps(self) -> Option<u32> {
        match self {
            Power::Wide | Power::Catch => Some(20 * STEPS),
            Power::Easy => Some(15 * STEPS),
            Power::Triple | Power::Life => None,
        }
    }

    /// Draws one, with Life among them or without.
    pub(super) fn draw(random: &mut Random, life: bool) -> Power {
        const POWERS: [Power; 4] = [Power::Wide, Power::Easy, Power::Triple, Power::Catch];
        let place = random.below(if life { 13 } else { 12 }) as usize;
        POWERS.get(place / 3).copied().unwrap_or(Power::Life)
    }
}

/// Whether a brick of `material` has a capsule, by a draw where it may.
pub(super) fn is_in(material: Material, random: &mut Random) -> bool {
    match material {
        Material::MossyStone => true,
        Material::Sandstone => random.below(4) == 0,
        Material::Clay | Material::Stone | Material::Glass => random.below(10) == 0,
        Material::Iron => false,
    }
}

/// A capsule that falls, or that waits to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Capsule {
    /// Tells it from the others for as long as it is there.
    pub(super) number: u32,
    pub(super) power: Power,
    /// Its middle before the last step and after it.
    pub(super) was: Point,
    pub(super) at: Point,
}

impl Capsule {
    pub(super) fn fall(&mut self) {
        self.at.y += FALLS;
    }

    /// Whether the paddle has it.
    pub(super) fn is_caught(&self, paddle: &Paddle) -> bool {
        let half = CAPSULE_HEIGHT / 2 * UNIT;
        paddle.touches(self.at.x, CAPSULE_WIDTH / 2, self.at.y - half, self.at.y + half)
    }

    /// Whether it is under the field.
    pub(super) fn is_gone(&self) -> bool {
        self.at.y - CAPSULE_HEIGHT / 2 * UNIT >= HEIGHT * UNIT
    }

    /// Whether it is one: a kept game may have been edited.
    pub(super) fn is_sound(&self) -> bool {
        let across = BRICK_WIDTH / 2 * UNIT..=(WIDTH - BRICK_WIDTH / 2) * UNIT;
        let down = 0..=(HEIGHT + CAPSULE_HEIGHT) * UNIT;
        [self.was, self.at].iter().all(|at| across.contains(&at.x) && down.contains(&at.y))
    }
}

/// The steps left of the powers that last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Lasting {
    wide: u32,
    easy: u32,
    catch: u32,
}

impl Lasting {
    /// Those that can last, in the order they are shown.
    pub(super) const POWERS: [Power; 3] = [Power::Wide, Power::Easy, Power::Catch];

    pub(super) fn left(self, power: Power) -> u32 {
        match power {
            Power::Wide => self.wide,
            Power::Easy => self.easy,
            Power::Catch => self.catch,
            Power::Triple | Power::Life => 0,
        }
    }

    pub(super) fn has(self, power: Power) -> bool {
        self.left(power) > 0
    }

    /// Starts the time of `power` over.
    pub(super) fn start(&mut self, power: Power) {
        let steps = power.steps().unwrap_or(0);
        match power {
            Power::Wide => self.wide = steps,
            Power::Easy => self.easy = steps,
            Power::Catch => self.catch = steps,
            Power::Triple | Power::Life => {}
        }
    }

    /// Lets a step go by, and answers which powers ended with it.
    pub(super) fn tick(&mut self) -> impl Iterator<Item = Power> + use<> {
        let before = *self;
        for steps in [&mut self.wide, &mut self.easy, &mut self.catch] {
            *steps = steps.saturating_sub(1);
        }
        let after = *self;
        Lasting::POWERS.into_iter().filter(move |&p| before.has(p) && !after.has(p))
    }

    /// Whether none lasts longer than it can: a kept game may have been
    /// edited.
    pub(super) fn is_sound(self) -> bool {
        Lasting::POWERS.into_iter().all(|power| Some(self.left(power)) <= power.steps())
    }
}
