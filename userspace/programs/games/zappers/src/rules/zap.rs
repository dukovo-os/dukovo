// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Zap: a bolt that leaps from the ship to the nearest drone and on from
//! each to the next.

use super::place::{Place, meet};
use super::shot::is_in_field;
use super::{Event, Game};

/// The meter when it is full: 12 parts, each filled by halves.
pub(super) const FULL: u8 = 24;
/// The most drones a bolt goes to, and how far it leaps from one to the next.
const LEAPS: usize = 6;
const LEAP: i32 = 150 * Place::UNIT;
/// The hits a boss's part takes from it.
const PART_TAKES: u16 = 6;
/// The drones after which each brings more points, and how many more.
const FEW: usize = 3;
const MORE: u32 = 100;
/// How far from the bolt a shot is gone.
const BURNS: i32 = 20 * Place::UNIT;

/// What the bolt goes to.
enum Target {
    Drone(usize),
    Piece(usize),
}

impl Game {
    /// Sends the Zap, if the meter is full and there is something to go to.
    pub(super) fn zap(&mut self, events: &mut Vec<Event>) {
        if self.meter < FULL || !self.ship.is_there() {
            return;
        }
        let mut points = vec![self.ship.place];
        let mut downs = Vec::new();
        let (mut score, mut drones, mut piece) = (0, 0, None);
        while drones < LEAPS && piece.is_none() {
            let from = points[points.len() - 1];
            let most = if points.len() == 1 { i32::MAX } else { LEAP };
            let Some((target, place)) = self.nearest(from, most) else { break };
            points.push(place);
            match target {
                Target::Drone(number) => {
                    drones += 1;
                    let more = if drones > FEW { MORE } else { 0 };
                    let worth = self.drones[number].kind.worth(true) + more;
                    score += worth;
                    self.take_down(number, Some(worth), &mut downs);
                }
                Target::Piece(number) => piece = Some((number, place)),
            }
        }
        if points.len() == 1 {
            return;
        }
        self.meter = 0;
        let near = |shot: Place| {
            points.windows(2).any(|leap| meet((leap[0], leap[1]), (shot, shot), BURNS))
        };
        self.shots.retain(|shot| !near(shot.place));
        events.push(Event::Zapped { points, drones: drones as u8, score });
        events.append(&mut downs);
        if let Some((number, place)) = piece {
            self.hurt(number, PART_TAKES, place, events);
        }
    }

    /// The nearest drone or open part of a boss to `from` within `most`.
    fn nearest(&self, from: Place, most: i32) -> Option<(Target, Place)> {
        let drones = self
            .drones
            .iter()
            .enumerate()
            .filter(|(_, drone)| drone.is_there() && is_in_field(drone.place));
        let drones = drones.map(|(number, drone)| (Target::Drone(number), drone.place));
        let pieces = self.fight.iter().flat_map(|fight| {
            let open = fight.pieces.iter().enumerate().filter(|(_, piece)| fight.is_open(piece));
            open.map(|(number, piece)| (Target::Piece(number), piece.place))
        });
        drones
            .chain(pieces)
            .filter(|(_, place)| (*place - from).length() <= most)
            .min_by_key(|(_, place)| (*place - from).square())
    }
}
