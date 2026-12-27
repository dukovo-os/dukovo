// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What drones and bosses fire at, and what comes of it.

use dukui::Random;

use super::choice::Press;
use super::place::{Place, Turn};
use super::shot::{MOST_SHOTS, Shot, WIDEST_AIM, aim};
use super::{Event, HEIGHT};

/// Nothing is fired from nearer to the ship than this, nor from lower than
/// the last row of any figure, so there is always time to go out of the way.
const TOO_NEAR: i32 = 110 * Place::UNIT;
const TOO_LOW: i32 = 400 * Place::UNIT;

/// The sky in one step, for whatever fires in it.
pub(crate) struct Sky<'a> {
    pub(crate) press: Press,
    /// Where the ship is, unless it is lost.
    pub(crate) ship: Option<Place>,
    pub(crate) random: &'a mut Random,
    pub(crate) shots: &'a mut Vec<Shot>,
    pub(crate) events: &'a mut Vec<Event>,
}

impl Sky<'_> {
    /// Fires a shot from `from` for each of `aside`, so many degrees to the
    /// right of the way to the ship.
    pub(crate) fn fire_at_ship(&mut self, from: Place, aside: &[i32]) {
        let Some(ship) = self.ship else { return };
        if from.y > TOO_LOW || (ship - from).length() < TOO_NEAR {
            return;
        }
        let widest = aside.iter().map(|degrees| degrees.abs()).max().unwrap_or(0);
        let way = aim(from, ship, WIDEST_AIM - widest);
        let ways = aside.iter().map(|&degrees| way.turned(Turn::degrees(degrees)));
        self.fire(from, ways, self.press.shots());
    }

    /// Fires a ring of eight slow shots from `from`, the first of them
    /// `turned` from straight down.
    pub(crate) fn fire_ring(&mut self, from: Place, turned: i32) {
        let ways = (0..8).map(|at| Turn::degrees(45 * at + turned).way(HEIGHT));
        self.fire(from, ways, self.press.pace(SLOW_SHOTS));
    }

    /// Lets a row of slow shots fall from the height `y`, but for a gap.
    pub(crate) fn drop_thread(&mut self, y: i32, gap: i32) {
        let by = Place { x: 0, y: self.press.pace(SLOW_SHOTS) };
        for x in (0..24).map(|at| (10 + 20 * at) * Place::UNIT) {
            if (x - gap).abs() > GAP / 2 {
                self.add(Shot::new(Place { x, y }, by));
            }
        }
        self.events.push(Event::Fired { place: Place { x: gap, y } });
    }

    fn fire(&mut self, from: Place, ways: impl Iterator<Item = Place>, pace: i32) {
        for way in ways {
            self.add(Shot::new(from, way.of_length(pace)));
        }
        self.events.push(Event::Fired { place: from });
    }

    fn add(&mut self, shot: Shot) {
        if self.shots.len() < MOST_SHOTS {
            self.shots.push(shot);
        }
    }
}

/// How far the shots of a ring and of a thread go in a second at Normal, in
/// units.
const SLOW_SHOTS: i32 = 130;
/// How wide the gap in a thread is. The ship's shape is little more than
/// half of it.
pub(crate) const GAP: i32 = 96 * Place::UNIT;
