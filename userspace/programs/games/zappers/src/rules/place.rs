// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Places and turning in whole numbers.
//!
//! A [`Place`] is a pair of `i32` with 8 bits of fraction: 256 to a unit of
//! the field, which is finer than any screen shows. Nothing in a game is
//! farther than [`FAR`] from the field's corner, 2¹⁹ of these, so a sum of
//! places has 11 bits to spare, and products are taken in `i64`, where the
//! largest, of a cubic curve, stays under 2⁵⁵. Nothing drifts: what flies
//! straight adds the same whole number at each step, and what flies a curve
//! or hangs in a figure has its place worked out anew each time.
//!
//! A [`Turn`] is a part of a full turn, of which there are 2³², so it comes
//! round by itself. Sines are read from a table worked out while the game is
//! built, from whole numbers too.

use std::ops::{Add, Neg, Sub};

use serde::{Deserialize, Serialize};

/// The farthest anything may be from the field's corner, either way.
pub(crate) const FAR: i32 = 2048 * Place::UNIT;

/// A place in the field, or the way from one place to another. The field's
/// corner at the top left is zero, and y grows downward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// To the right, in 256ths of a unit.
    pub x: i32,
    /// Down, in 256ths of a unit.
    pub y: i32,
}

impl Place {
    /// How many of a place's numbers make a unit of the field.
    pub const UNIT: i32 = 256;

    /// The place at whole units.
    #[must_use]
    pub const fn units(x: i32, y: i32) -> Place {
        Place { x: x * Place::UNIT, y: y * Place::UNIT }
    }

    /// The length of a way, in 256ths of a unit.
    pub(crate) fn length(self) -> i32 {
        self.square().isqrt() as i32
    }

    /// The square of the length.
    pub(crate) fn square(self) -> i64 {
        i64::from(self.x).pow(2) + i64::from(self.y).pow(2)
    }

    /// This way with another length; straight down for a way of none.
    pub(crate) fn of_length(self, length: i32) -> Place {
        let long = i64::from(self.length());
        if long == 0 {
            return Place { x: 0, y: length };
        }
        let part = |along: i32| (i64::from(along) * i64::from(length) / long) as i32;
        Place { x: part(self.x), y: part(self.y) }
    }

    /// This way turned by `turn`, from down toward the right.
    pub(crate) fn turned(self, turn: Turn) -> Place {
        let (sine, cosine) = (i64::from(turn.sine()), i64::from(turn.cosine()));
        let (x, y) = (i64::from(self.x), i64::from(self.y));
        let part = |sum: i64| ((sum + i64::from(Turn::ONE / 2)) >> Turn::BITS) as i32;
        Place { x: part(x * cosine + y * sine), y: part(y * cosine - x * sine) }
    }

    /// `part` of this way, in 65536ths.
    pub(crate) fn part(self, part: u32) -> Place {
        let of = |along: i32| ((i64::from(along) * i64::from(part)) >> 16) as i32;
        Place { x: of(self.x), y: of(self.y) }
    }

    /// Whether the place is one that things in a game have.
    pub(crate) fn is_near(self) -> bool {
        let near = -FAR..=FAR;
        near.contains(&self.x) && near.contains(&self.y)
    }
}

impl Add for Place {
    type Output = Place;

    fn add(self, other: Place) -> Place {
        Place { x: self.x + other.x, y: self.y + other.y }
    }
}

impl Sub for Place {
    type Output = Place;

    fn sub(self, other: Place) -> Place {
        Place { x: self.x - other.x, y: self.y - other.y }
    }
}

impl Neg for Place {
    type Output = Place;

    fn neg(self) -> Place {
        Place { x: -self.x, y: -self.y }
    }
}

/// Whether two things came within `reach` of each other in a step, one of
/// which went from the first place to the second of `one` while the other did
/// so of `other`. Both go straight and evenly, so nothing is passed through,
/// however fast.
pub(crate) fn meet(one: (Place, Place), other: (Place, Place), reach: i32) -> bool {
    let from = one.0 - other.0;
    let to = one.1 - other.1;
    let clear = |a: i32, b: i32| a.min(b) > reach || a.max(b) < -reach;
    if clear(from.x, to.x) || clear(from.y, to.y) {
        return false;
    }
    let reach = i64::from(reach).pow(2);
    if from.square() <= reach || to.square() <= reach {
        return true;
    }
    let way = to - from;
    let (dx, dy) = (i64::from(way.x), i64::from(way.y));
    // How far along the way the nearest place is, times the way's length.
    let along = -(i64::from(from.x) * dx + i64::from(from.y) * dy);
    if along <= 0 || along >= way.square() {
        return false;
    }
    let across = i64::from(from.x) * dy - i64::from(from.y) * dx;
    // Both are near each other here, so the squares fit; a kept game's
    // numbers are no larger than FAR, for which only i128 does.
    i128::from(across).pow(2) <= i128::from(reach) * i128::from(way.square())
}

/// A part of a full turn. Straight down is none, and it grows toward the
/// right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn(pub u32);

/// The sines of a quarter turn in 256 parts, in [`Turn::ONE`]ths.
const SINES: [i32; 257] = sines();

const fn sines() -> [i32; 257] {
    /// A quarter turn in radians, and one, with 30 bits of fraction.
    const QUARTER: i64 = 1_686_629_713;
    const WHOLE: i64 = 1 << 30;
    let mut sines = [0; 257];
    let mut at = 0;
    while at <= 256 {
        let angle = QUARTER * at / 256;
        let square = (angle * angle) >> 30;
        // The sine's series, x − x³/3! + x⁵/5! − …, from its last term in.
        let mut sum = WHOLE;
        let mut term = 13;
        while term > 1 {
            sum = WHOLE - ((square * sum) >> 30) / (term * (term - 1));
            term -= 2;
        }
        let sine = (angle * sum) >> 30;
        sines[at as usize] = ((sine + (WHOLE >> (Turn::BITS + 1))) >> (30 - Turn::BITS)) as i32;
        at += 1;
    }
    sines
}

impl Turn {
    /// The bits of fraction of a sine.
    pub(crate) const BITS: u32 = 14;
    /// The sine of a quarter turn.
    pub(crate) const ONE: i32 = 1 << Turn::BITS;

    /// A turn of whole degrees.
    pub(crate) const fn degrees(degrees: i32) -> Turn {
        // The low 32 bits are the turn, whichever way it goes.
        Turn((((degrees as i64) << 32) / 360) as u32)
    }

    /// The turn of each step of something that comes round once in this many
    /// tenths of a second.
    pub(crate) const fn round_in(tenths: u32) -> Turn {
        Turn(((1 << 32) / (tenths as u64 * super::STEPS as u64 / 10)) as u32)
    }

    /// This turn `times` over.
    pub(crate) fn times(self, times: u32) -> Turn {
        Turn(self.0.wrapping_mul(times))
    }

    pub(crate) fn sine(self) -> i32 {
        const QUARTER: u32 = 1 << 30;
        let into = self.0 % QUARTER;
        let (rises, falls) = (self.0 & QUARTER == 0, self.0 >= 2 * QUARTER);
        let into = if rises { into } else { QUARTER - into };
        let at = (into >> 22) as usize;
        let sine = if at == 256 {
            Turn::ONE
        } else {
            let part = ((into >> 8) & 0x3fff) as i32;
            SINES[at] + (((SINES[at + 1] - SINES[at]) * part + (1 << 13)) >> 14)
        };
        if falls { -sine } else { sine }
    }

    pub(crate) fn cosine(self) -> i32 {
        Turn(self.0.wrapping_add(1 << 30)).sine()
    }

    /// The way of `length` that this turn from straight down points.
    pub(crate) fn way(self, length: i32) -> Place {
        Place { x: 0, y: length }.turned(self)
    }
}

impl Add for Turn {
    type Output = Turn;

    fn add(self, other: Turn) -> Turn {
        Turn(self.0.wrapping_add(other.0))
    }
}

impl Neg for Turn {
    type Output = Turn;

    fn neg(self) -> Turn {
        Turn(self.0.wrapping_neg())
    }
}
