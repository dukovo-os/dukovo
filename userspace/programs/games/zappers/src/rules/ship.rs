// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ship: what the person does with it and where it goes.

use serde::{Deserialize, Serialize};

use super::place::Place;
use super::{HEIGHT, MIDDLE, STEPS};

/// How far from the ship's middle its core reaches: it is 7 units across.
pub(crate) const CORE: i32 = 7 * Place::UNIT / 2;
/// How far the ship goes in a step by keys: 420 units a second.
const BY_KEYS: i32 = 420 * Place::UNIT / STEPS as i32;
/// How far it goes in a step after the pointer. At 2,880 units a second it
/// is there in the next frame or the one after, and still passes through
/// nothing on its way.
const BY_POINTER: i32 = 12 * Place::UNIT;
/// The steps in which it comes up to its speed: an eighth of a second, so a
/// short press makes a short way.
const STARTS: u8 = (STEPS / 8) as u8;
/// The share of its speed for fine moves, in percent.
const SLOW: i32 = 40;
/// The steps until a lost ship is back: a second and a half.
pub(crate) const AWAY: u16 = (STEPS * 3 / 2) as u16;
/// The steps nothing can hit it once it is back: two seconds.
pub(crate) const COVER: u16 = (STEPS * 2) as u16;

/// Where the ship is to go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Steer {
    /// Nowhere.
    #[default]
    Still,
    /// On, by the keys held: each number is -1, 0 or 1, to the right and
    /// down.
    Keys {
        /// Left or right.
        x: i8,
        /// Up or down.
        y: i8,
        /// Whether for a fine move, at two fifths of the speed.
        slow: bool,
    },
    /// To this place, or as near as the ship may go: that of the pointer or
    /// of a finger.
    To(Place),
}

/// What the person does in a step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Input {
    /// Where the ship is to go.
    pub steer: Steer,
    /// Whether the ship fires, for as long as this is so.
    pub fire: bool,
    /// Whether the Zap was asked for in this step.
    pub zap: bool,
    /// Whether the person asked in this step to go on from a cleared stage.
    pub go_on: bool,
}

/// The ship.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Ship {
    pub(crate) before: Place,
    pub(crate) place: Place,
    /// The steps it has gone by keys without a rest, up to [`STARTS`].
    going: u8,
    /// The steps until it is back; 0 while it is there.
    pub(crate) away: u16,
    /// The steps nothing can hit it.
    pub(crate) cover: u16,
    /// The steps until it can fire again.
    pub(crate) reloads: u8,
}

impl Ship {
    /// The least and the greatest place it may have: its whole shape in the
    /// lowest third of the field.
    pub(crate) const FROM: Place = Place::units(16, 444);
    pub(crate) const TO: Place = Place::units(464, 612);

    pub(crate) fn new() -> Ship {
        let place = Place { x: MIDDLE, y: HEIGHT - 60 * Place::UNIT };
        Ship { before: place, place, going: 0, away: 0, cover: 0, reloads: 0 }
    }

    pub(crate) fn is_there(&self) -> bool {
        self.away == 0
    }

    /// Goes where it is steered. `speed` is the game's, in percent, which the
    /// ship makes up for.
    pub(crate) fn go(&mut self, steer: Steer, speed: u8) {
        self.before = self.place;
        let of_game = |length: i32| length * 100 / i32::from(speed);
        let way = match steer {
            Steer::Keys { x, y, slow } if (x, y) != (0, 0) => {
                self.going = (self.going + 1).min(STARTS);
                let most = of_game(BY_KEYS) * if slow { SLOW } else { 100 } / 100;
                let length = most * i32::from(self.going) / i32::from(STARTS);
                let way = Place::units(i32::from(x.signum()), i32::from(y.signum()));
                way.of_length(length)
            }
            Steer::To(place) => {
                self.going = 0;
                let way = Ship::nearest(place) - self.place;
                let most = of_game(BY_POINTER);
                if way.length() > most { way.of_length(most) } else { way }
            }
            Steer::Still | Steer::Keys { .. } => {
                self.going = 0;
                Place::default()
            }
        };
        self.place = Ship::nearest(self.place + way);
    }

    /// The nearest place to `place` that the ship may have.
    pub(crate) fn nearest(place: Place) -> Place {
        Place {
            x: place.x.clamp(Ship::FROM.x, Ship::TO.x),
            y: place.y.clamp(Ship::FROM.y, Ship::TO.y),
        }
    }

    /// Whether a kept ship is one there can be.
    pub(crate) fn sound(&self) -> bool {
        let there = |place| Ship::nearest(place) == place;
        there(self.place)
            && there(self.before)
            && self.going <= STARTS
            && self.away <= AWAY
            && self.cover <= COVER
            && u32::from(self.reloads) <= STEPS
    }
}
