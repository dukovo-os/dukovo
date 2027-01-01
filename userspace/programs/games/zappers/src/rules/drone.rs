// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The four kinds of drones, where one is and what it is about to do.

use dukui::Random;
use serde::{Deserialize, Serialize};

use super::choice::Press;
use super::place::{Place, Turn};
use super::shot::Gun;
use super::way::Way;
use super::{HEIGHT, MIDDLE, WIDTH};

/// How far from a drone's middle a bolt's middle still hits it: nearly its
/// whole shape, which is 30 units across.
pub(crate) const REACH: i32 = 15 * Place::UNIT;
/// How long a Prism stands on its way down, and what of it is behind when it
/// fires.
pub(crate) const STANDS: u16 = 168;

/// A kind of drone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// Dives fast and nearly straight, and fires once.
    Dart,
    /// Weaves as it dives, and fires twice.
    Kite,
    /// Dives in a bow. From stage 11 on it splits into two Darts.
    Seed,
    /// Takes two hits, stops halfway and fires a fan of three.
    Prism,
}

impl Kind {
    /// The hits it takes.
    #[must_use]
    pub fn hits(self) -> u8 {
        if self == Kind::Prism { 2 } else { 1 }
    }

    /// The points for it.
    #[must_use]
    pub fn worth(self, diving: bool) -> u32 {
        let in_place = match self {
            Kind::Dart => 30,
            Kind::Kite => 60,
            Kind::Seed => 90,
            Kind::Prism => 120,
        };
        if diving { 2 * in_place } else { in_place }
    }

    /// How far it dives in a second at Normal, in units.
    pub(crate) fn dives(self) -> i32 {
        match self {
            Kind::Dart => 300,
            Kind::Kite => 230,
            Kind::Seed => 210,
            Kind::Prism => 170,
        }
    }

    /// How often it fires in a dive.
    fn shots(self) -> u8 {
        match self {
            Kind::Dart | Kind::Prism => 1,
            Kind::Kite => 2,
            Kind::Seed => 0,
        }
    }
}

/// What a drone is about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Flight {
    /// It is out of sight, and comes so many steps after the waves of its
    /// group were called.
    Waits { group: u8, steps: u16 },
    /// It flies to its seat.
    Comes(Way),
    /// It is in its seat, and leaves it for a dive in so many steps.
    InPlace { leaves: Option<u16> },
    /// It dives. A Prism has stood so long on its way.
    Dives { way: Way, stood: u16 },
}

/// A drone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Drone {
    pub(crate) kind: Kind,
    /// Its seat in the figure; none for one that split off or came with a
    /// boss, which leaves the field for good.
    pub(crate) seat: Option<u8>,
    /// The hits it still takes.
    pub(crate) hits: u8,
    pub(crate) before: Place,
    pub(crate) place: Place,
    pub(crate) flight: Flight,
    pub(crate) gun: Gun,
    /// The shots it has left in this dive.
    pub(crate) shots: u8,
}

impl Drone {
    /// One of a figure, on its way to it.
    pub(crate) fn of_seat(kind: Kind, seat: u8, flight: Flight) -> Drone {
        Drone {
            kind,
            seat: Some(seat),
            hits: kind.hits(),
            before: Place::default(),
            place: Place::default(),
            flight,
            gun: Gun::default(),
            shots: 0,
        }
    }

    /// A Dart with no seat, which dives from `place` at once.
    pub(crate) fn loose(place: Place, way: Way, fires: bool) -> Drone {
        Drone {
            kind: Kind::Dart,
            seat: None,
            hits: Kind::Dart.hits(),
            before: place,
            place,
            flight: Flight::Dives { way, stood: 0 },
            gun: if fires { Gun::in_steps(FIRST_SHOT) } else { Gun::default() },
            shots: u8::from(fires),
        }
    }

    /// Whether it is in the field, where it can be hit.
    pub(crate) fn is_there(&self) -> bool {
        !matches!(self.flight, Flight::Waits { .. })
    }

    pub(crate) fn is_diving(&self) -> bool {
        matches!(self.flight, Flight::Dives { .. })
    }

    /// Whether it dives or is about to.
    pub(crate) fn is_leaving(&self) -> bool {
        self.is_diving() || matches!(self.flight, Flight::InPlace { leaves: Some(_) })
    }

    /// Sends it down at `ship`.
    pub(crate) fn dive(&mut self, ship: Place, random: &mut Random) {
        self.flight = Flight::Dives { way: self.kind.way(self.place, ship, random), stood: 0 };
        self.shots = self.kind.shots();
        // A Prism fires where it stands.
        if self.shots > 0 && self.kind != Kind::Prism {
            self.gun = Gun::in_steps(FIRST_SHOT);
        }
    }

    /// How far a dive goes in this step. A Prism slows down as it comes to
    /// where it stands.
    pub(crate) fn pace(&self, press: Press) -> i32 {
        let pace = press.pace(self.kind.dives());
        match &self.flight {
            Flight::Dives { way, .. } if self.kind == Kind::Prism && way.behind().0 == 0 => {
                let left = super::way::WHOLE - way.behind().1;
                // From three quarters of the way on, down to a quarter.
                let slower = ((i64::from(pace) * i64::from(left)) >> 14) as i32;
                pace.min(slower.max(pace / 4))
            }
            _ => pace,
        }
    }
}

/// The steps from the start of a dive to its first shot, and to the next.
pub(crate) const FIRST_SHOT: u16 = 130;
pub(crate) const NEXT_SHOT: u16 = 125;

/// How wide the half circle is by which a dive begins, from its middle.
const LOOP: i32 = 36;

impl Kind {
    /// The way of a dive from `from` at `ship` and out of the field.
    fn way(self, from: Place, ship: Place, random: &mut Random) -> Way {
        // It leaves to one side, and near the field's side always inward.
        let near = 90 * Place::UNIT;
        let side = if from.x < near {
            1
        } else if from.x > WIDTH - near || random.below(2) == 0 {
            -1
        } else {
            1
        };
        let across = |units: i32| side * units * Place::UNIT;
        let edge = 14 * Place::UNIT;
        let within = |x: i32| x.clamp(edge, WIDTH - edge);
        let target = Place { x: within(ship.x), y: ship.y.max(from.y + 60 * Place::UNIT) };
        let on = target.x + (target.x - from.x) / 4;
        let out = Place { x: within(on), y: HEIGHT + 60 * Place::UNIT };
        // Half a circle over the top of its seat, and down.
        let over = Place { x: within(from.x + across(LOOP)), y: from.y - LOOP * Place::UNIT };
        let down = Place { x: within(from.x + across(2 * LOOP)), y: from.y };
        let up = Place { x: 0, y: -LOOP * Place::UNIT * 5 / 3 };
        let between = |from: Place, part: i32, aside: i32| Place {
            x: within(from.x + (target.x - from.x) * part / 6 + across(aside)),
            y: from.y + (target.y - from.y) * part / 6,
        };
        match self {
            Kind::Dart => Way::through(up, &[from, over, down, target, out]),
            Kind::Kite => {
                let weaves = [between(down, 2, -50), between(down, 4, 50)];
                Way::through(up, &[from, over, down, weaves[0], weaves[1], target, out])
            }
            Kind::Seed => Way::through(up, &[from, over, down, between(down, 3, 70), target, out]),
            Kind::Prism => {
                let lead = Place::units(side * 40, 80);
                // High enough to leave time to go out of the way of its fan.
                let halfway = between(from, 3, 0);
                let y = halfway.y.min(300 * Place::UNIT).max(from.y + 40 * Place::UNIT);
                Way::through(lead, &[from, Place { y, ..halfway }, target, out])
            }
        }
    }
}

/// The way of a Dart that came off a Seed at `from`, to the left or the
/// right of the way to the `ship`.
pub(crate) fn split_way(from: Place, ship: Place, left: bool) -> Way {
    let side = if left { -Place::UNIT } else { Place::UNIT };
    let middle = (from.y + ship.y) / 2;
    let edge = 14 * Place::UNIT;
    let within = |x: i32| x.clamp(edge, WIDTH - edge);
    let aside = Place { x: within((from.x + ship.x) / 2 + 70 * side), y: middle };
    let out = Place { x: within(ship.x + 30 * side), y: HEIGHT + 60 * Place::UNIT };
    Way::through(Place { x: 120 * side, y: 0 }, &[from, aside, out])
}

/// The way of a Dart that comes from above the field with a boss.
pub(crate) fn boss_dart_way(from: Place, ship: Place) -> Way {
    let inward = if from.x < MIDDLE { 1 } else { -1 };
    let aside = Place { x: from.x + inward * 30 * Place::UNIT, y: 150 * Place::UNIT };
    let out = Place { x: ship.x + (ship.x - aside.x) / 4, y: HEIGHT + 60 * Place::UNIT };
    Way::through(Turn::default().way(200 * Place::UNIT), &[from, aside, ship, out])
}
