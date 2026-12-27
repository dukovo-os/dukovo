// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What flies straight: the ship's bolts, the drones' shots and the capsules;
//! and the guns that brighten before they fire.

use serde::{Deserialize, Serialize};

use super::place::{Place, Turn};
use super::powers::Power;
use super::{HEIGHT, STEPS, WIDTH};

/// How long whatever will fire brightens before: half a second.
pub(crate) const WARNING: u16 = (STEPS / 2) as u16;
/// The most shots in the air. No stage comes near it, so it only holds what
/// a kept game may have.
pub(crate) const MOST_SHOTS: usize = 96;
/// How far from straight down a shot may be aimed, in degrees.
pub(crate) const WIDEST_AIM: i32 = 35;

/// Something that fires in so many steps, or never if there are none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Gun(pub(crate) u16);

impl Gun {
    pub(crate) fn in_steps(steps: u16) -> Gun {
        Gun(steps)
    }

    /// Whether it is about to fire at some time.
    pub(crate) fn is_set(self) -> bool {
        self.0 > 0
    }

    /// Counts a step, and answers whether it fires in it.
    pub(crate) fn fires(&mut self) -> bool {
        let last = self.0 == 1;
        self.0 = self.0.saturating_sub(1);
        last
    }

    /// How bright it is, from 0 to 255 as it fires.
    pub(crate) fn bright(self) -> u8 {
        match self.0 {
            0 => 0,
            left => (u32::from(WARNING.saturating_sub(left)) * 255 / u32::from(WARNING - 1)) as u8,
        }
    }

    /// Holds it back by a second, so that it brightens anew.
    pub(crate) fn hold(&mut self) {
        if self.is_set() {
            self.0 = self.0.saturating_add(2 * WARNING);
        }
    }
}

/// How near a shot came to the ship.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Near {
    Never,
    /// It is near now.
    Here,
    /// It has filled the meter, which each does once, or touched a ship that
    /// nothing can hit.
    Counted,
}

/// A shot of a drone or a boss.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Shot {
    pub(crate) before: Place,
    pub(crate) place: Place,
    /// How far it goes in a step.
    pub(crate) by: Place,
    pub(crate) near: Near,
}

impl Shot {
    pub(crate) fn new(place: Place, by: Place) -> Shot {
        Shot { before: place, place, by, near: Near::Never }
    }

    pub(crate) fn go(&mut self) {
        self.before = self.place;
        self.place = self.place + self.by;
    }

    /// Whether it is still in the field, or just outside.
    pub(crate) fn is_in_field(&self) -> bool {
        is_in_field(self.place)
    }
}

/// Whether something small at `place` can still be seen.
pub(crate) fn is_in_field(place: Place) -> bool {
    let edge = 12 * Place::UNIT;
    (-edge..=WIDTH + edge).contains(&place.x) && (-edge..=HEIGHT + edge).contains(&place.y)
}

/// The way from `from` to the `ship`, but never farther from straight down
/// than `widest` degrees.
pub(crate) fn aim(from: Place, ship: Place, widest: i32) -> Place {
    let way = ship - from;
    let limit = Turn::degrees(widest);
    let (sine, cosine) = (i64::from(limit.sine()), i64::from(limit.cosine()));
    if way.y > 0 && i64::from(way.x.abs()) * cosine <= i64::from(way.y) * sine {
        return way;
    }
    let turn = if way.x < 0 { -limit } else { limit };
    turn.way(HEIGHT)
}

/// A bolt of the ship.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Bolt {
    pub(crate) before: Place,
    pub(crate) place: Place,
    pub(crate) by: Place,
    /// The number of its volley in the stage, from 1.
    pub(crate) volley: u32,
    /// Whether one of its volley has hit.
    pub(crate) hit: bool,
}

/// A capsule on its way down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Capsule {
    pub(crate) power: Power,
    pub(crate) before: Place,
    pub(crate) place: Place,
}
