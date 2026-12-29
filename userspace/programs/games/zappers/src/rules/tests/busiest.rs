// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game in which everything happens at once.

use dukui::Random;

use super::*;
use crate::rules::zap::FULL;
use crate::stages;

/// The drones, how many of them dive, which is the most the rules send at
/// once, and the shots.
const DRONES: usize = 26;
const DIVERS: usize = 5;
const SHOTS: i32 = 40;

/// A game under way with 26 drones, five of which dive while the others hang
/// in their figure, 40 shots among them and a full Zap. Nothing hits the
/// ship, so that it lasts.
pub(crate) fn busiest() -> Game {
    let has_seats = |&number: &u8| {
        stages::stage(number).is_ok_and(|stage| stage.boss.is_none() && stage.seats.len() >= DRONES)
    };
    let stage = (1..=stages::COUNT).rev().find(has_seats).expect("a stage with many drones");
    let mut game = begun(stage, Speed::Fast);
    game.set_help(Help { nothing_hits: true, ..Help::default() });
    let (ship, mut random) = (game.ship.place, Random::from_seed(7));
    game.drones.truncate(DRONES);
    for (number, drone) in game.drones.iter_mut().enumerate() {
        let seat = usize::from(drone.seat.expect("each has a seat"));
        drone.place = game.stage.seats[seat].place;
        (drone.before, drone.flight) = (drone.place, Flight::InPlace { leaves: None });
        if number % (DRONES / DIVERS) == 1 && number / (DRONES / DIVERS) < DIVERS {
            drone.dive(ship, &mut random);
        }
    }
    let place = |number| (30 + number % 10 * 46, 40 + number / 10 * 90 + number % 3 * 25);
    game.shots = (0..SHOTS).map(place).map(|(x, y)| shot(x, y)).collect();
    game.meter = FULL;
    game
}
