// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a stage's figure is made of: seats for drones, how the whole of it
//! moves, who leaves it first, and the ways by which its drones come.

use super::drone::Kind;
use super::place::{Place, Turn};
use super::way::Way;

/// The seat of a drone: a star of the figure, or a point on a line of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seat {
    pub(crate) place: Place,
    pub(crate) kind: Kind,
    /// Which line it is on, for a seat that is none of the stars.
    pub(crate) line: Option<u8>,
}

/// How a figure moves as a whole. Each begins where the figure is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Moves {
    Still,
    /// So many units to each side.
    Sways(i32),
    /// So many units down and back up.
    Dips(i32),
    /// Its sides fold toward the middle of the field, by so many percent.
    Flutters(i32),
    /// Like a pendulum, so many degrees to each side of a place.
    Swings(i32, Place),
    /// Round and round a place.
    Turns(Place),
}

impl Moves {
    /// Where the seat at `place` is `steps` after the stage began.
    pub(crate) fn place(self, place: Place, steps: u32) -> Place {
        const SWAY: Turn = Turn::round_in(64);
        const DIP: Turn = Turn::round_in(80);
        const FLUTTER: Turn = Turn::round_in(36);
        const SWING: Turn = Turn::round_in(72);
        const ROUND: Turn = Turn::round_in(360);
        let of = |sine: i32, most: i32| (sine * most) >> (Turn::BITS - 8);
        // From 0 to twice ONE and back.
        let there_and_back = |turn: Turn| Turn::ONE - turn.times(steps).cosine();
        match self {
            Moves::Still => place,
            Moves::Sways(units) => {
                Place { x: place.x + of(SWAY.times(steps).sine(), units), ..place }
            }
            Moves::Dips(units) => {
                Place { y: place.y + of(there_and_back(DIP), units) / 2, ..place }
            }
            Moves::Flutters(percent) => {
                let middle = super::MIDDLE;
                let folded = i64::from(there_and_back(FLUTTER)) * i64::from(percent) / 200;
                let in_by = (i64::from(place.x - middle) * folded) >> Turn::BITS;
                Place { x: place.x - in_by as i32, ..place }
            }
            Moves::Swings(degrees, about) => {
                let turn =
                    i64::from(Turn::degrees(degrees).0) * i64::from(SWING.times(steps).sine());
                // Under a full turn either way; the low 32 bits are the turn.
                about + (place - about).turned(Turn((turn >> Turn::BITS) as u32))
            }
            Moves::Turns(about) => about + (place - about).turned(ROUND.times(steps)),
        }
    }
}

/// Which drones of a figure dive first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum First {
    /// Any of them.
    Any,
    /// The lowest.
    Lowest,
    /// The nearest to the ship from side to side.
    Nearest,
    /// The outermost of the left and of the right half in turn.
    Sides,
    /// Those on the stars.
    Stars,
    /// Those that came first.
    Leaders,
    /// Those of one line of the figure, all of them.
    Line,
}

/// Who dives first and how many follow one another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Dives {
    pub(crate) first: First,
    pub(crate) together: u8,
}

/// The side from which a wave comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    /// The first from the left, the next from the right, and so on.
    Both,
}

/// The way a wave comes in before its drones part to their seats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    /// Straight down, each to its own seat.
    Falls,
    /// In a wide bow under the figure.
    Bow,
    /// Round in a loop.
    Loop,
    /// Down in bends.
    Snake,
    /// From one side to the other and back.
    Crosses,
}

/// Drones that come one behind the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wave {
    pub(crate) entry: Entry,
    pub(crate) side: Side,
    /// Whether it waits until few of the waves before it are left.
    pub(crate) later: bool,
    /// The seats of its drones, in the order they come.
    pub(crate) seats: Vec<u8>,
}

impl Wave {
    /// The way of its drone of `number` to a seat at `seat`.
    pub(crate) fn way(&self, number: usize, seat: Place) -> Way {
        let from_left = match self.side {
            Side::Left => true,
            Side::Right => false,
            Side::Both => number.is_multiple_of(2),
        };
        let places: &[(i32, i32)] = match self.entry {
            Entry::Falls => {
                let above = Place { y: -OUT, ..seat };
                return Way::through(seat - above, &[above, seat]);
            }
            Entry::Bow => &[(-30, 90), (90, 260), (300, 300), (420, 180)],
            Entry::Loop => &[(-30, 190), (150, 290), (250, 180), (150, 90), (60, 190), (200, 300)],
            Entry::Snake => &[(110, -30), (60, 80), (200, 150), (70, 230), (240, 300)],
            Entry::Crosses => &[(-30, 40), (180, 110), (430, 200), (300, 300), (110, 260)],
        };
        let turned = |&(x, y): &(i32, i32)| Place::units(if from_left { x } else { 480 - x }, y);
        let mut places: Vec<Place> = places.iter().map(turned).collect();
        let lead = places[1] - places[0];
        places.push(seat);
        Way::through(lead, &places)
    }
}

/// How far above the field a drone is out of sight.
pub(crate) const OUT: i32 = 24 * Place::UNIT;
