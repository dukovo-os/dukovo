// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ways drones fly: smooth curves through a few places, walked at an even
//! speed in whole numbers.
//!
//! Each part of a way is a cubic Bézier curve, and where two meet both go the
//! same way, so a drone never turns on the spot. How far it is along a curve
//! is kept in 65536ths, and its place is worked out from the curve each time.
//! The speed is even because each step goes on by the wanted length divided
//! by how fast the curve runs there.

use serde::{Deserialize, Serialize};

use super::place::Place;

/// The end of a curve, in parts of it.
pub(crate) const WHOLE: u32 = 1 << 16;
/// The length at which two ways are compared by where they lead.
const EVEN: i32 = 1 << 14;
/// The most curves a way has.
const MOST_CURVES: usize = 8;

/// A way and how far along it something is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Way {
    /// Where each curve begins, its two handles, and where it ends.
    curves: Vec<[Place; 4]>,
    at: usize,
    /// How much of the curve is behind, of [`WHOLE`].
    part: u32,
}

impl Way {
    /// The way through `places`, of which there are two or more, that sets
    /// out as `lead` points; the longer it is, the later it bends.
    pub(crate) fn through(lead: Place, places: &[Place]) -> Way {
        // Through a place it goes halfway between how it comes and how it
        // leaves, and it bends the more slowly the farther the next one is.
        let straight = |at: usize| (places[at + 1] - places[at]).of_length(EVEN);
        let heading = |at: usize| match (at.checked_sub(1), at + 1 < places.len()) {
            (Some(before), true) => straight(before) + straight(at),
            (Some(before), false) => straight(before),
            (None, _) => straight(at),
        };
        let curves = (1..places.len())
            .map(|to| {
                let (a, d) = (places[to - 1], places[to]);
                let handle = (d - a).length() * 3 / 8;
                let sets_out = if to == 1 {
                    Place { x: lead.x / 3, y: lead.y / 3 }
                } else {
                    heading(to - 1).of_length(handle)
                };
                [a, a + sets_out, d - heading(to).of_length(handle), d]
            })
            .collect();
        Way { curves, at: 0, part: 0 }
    }

    /// The curve at hand, from 0, and how much of it is behind.
    pub(crate) fn behind(&self) -> (usize, u32) {
        (self.at, self.part)
    }

    /// Whether the curve at hand is the last.
    pub(crate) fn is_last(&self) -> bool {
        self.at + 1 >= self.curves.len()
    }

    /// Whether all of it is behind.
    pub(crate) fn is_over(&self) -> bool {
        self.at >= self.curves.len()
    }

    /// How far it is from where the way began.
    pub(crate) fn to_start(&self) -> i32 {
        self.curves.first().map_or(0, |curve| (self.place() - curve[0]).length())
    }

    /// How far it is from where the way ends.
    pub(crate) fn to_end(&self) -> i32 {
        self.curves.last().map_or(0, |curve| (self.place() - curve[3]).length())
    }

    /// Where on the way it is.
    pub(crate) fn place(&self) -> Place {
        let Some([a, b, c, d]) = self.curves.get(self.at) else {
            return self.curves.last().map_or_else(Place::default, |curve| curve[3]);
        };
        let t = i64::from(self.part);
        let s = i64::from(WHOLE) - t;
        // The four weights add up to 2³², and the places are at most 2¹⁹.
        let weights = [(s * s) >> 16, (3 * s * t) >> 16, (t * t) >> 16];
        let weights = [weights[0] * s, weights[1] * s, 3 * weights[2] * s, weights[2] * t];
        let sum = |along: fn(&Place) -> i32| {
            let places = [a, b, c, d];
            let sum: i64 = (0..4).map(|at| weights[at] * i64::from(along(places[at]))).sum();
            ((sum + (1 << 31)) >> 32) as i32
        };
        Place { x: sum(|place| place.x), y: sum(|place| place.y) }
    }

    /// How fast the curve at hand runs, in 256ths of a unit for the whole of
    /// it.
    fn pace(&self, [a, b, c, d]: &[Place; 4]) -> i64 {
        let t = i64::from(self.part);
        let s = i64::from(WHOLE) - t;
        let sum = |along: fn(Place) -> i32| {
            let sides = [*b - *a, *c - *b, *d - *c].map(|side| i64::from(along(side)));
            3 * ((sides[0] * s * s + 2 * sides[1] * s * t + sides[2] * t * t) >> 32)
        };
        let (x, y) = (sum(|side| side.x), sum(|side| side.y));
        (x * x + y * y).isqrt()
    }

    /// Goes on by `length`, in 256ths of a unit.
    pub(crate) fn go(&mut self, length: i32) {
        let mut left = i64::from(length);
        while left > 0 {
            let Some(curve) = self.curves.get(self.at) else { return };
            // Where a curve hardly runs, as in a sharp bend, its parts are
            // passed quickly, but never the whole of it in under 16 steps.
            let pace = self.pace(curve).max(left * 16);
            let parts = left * i64::from(WHOLE) / pace;
            let part = i64::from(self.part) + parts.max(1);
            if part < i64::from(WHOLE) {
                self.part = part as u32;
                return;
            }
            left = (part - i64::from(WHOLE)) * pace / i64::from(WHOLE);
            self.at += 1;
            self.part = 0;
        }
    }

    /// Whether a kept way is one that can be flown.
    pub(crate) fn sound(&self) -> bool {
        (1..=MOST_CURVES).contains(&self.curves.len())
            && self.curves.iter().flatten().all(|place| place.is_near())
            && self.at <= self.curves.len()
            && self.part < WHOLE
    }
}
