// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The design's rules, each by example, and games played by the thousand.

mod bosses;
pub(crate) mod busiest;
mod drones;
mod games;
mod keeping;
mod places;
pub(crate) mod player;
mod safe;
mod seen;
mod ship;
mod stages;
mod zap;

use std::sync::atomic::{AtomicUsize, Ordering};

use super::drone::{Drone, Flight};
use super::shot::Shot;
use super::{
    Boss, Choice, Ending, Event, Game, Help, Input, Kind, OPENING, Part, Place, Power, STEPS,
    Speed, Status, Steer,
};

/// Nothing pressed.
const REST: Input = Input { steer: Steer::Still, fire: false, zap: false, go_on: false };
/// The fire button held.
const FIRE: Input = Input { fire: true, ..REST };
/// The Zap asked for.
const ZAP: Input = Input { zap: true, ..REST };

fn one(stage: u8, speed: Speed) -> Choice {
    Choice::One { stage, speed }
}

fn keys(x: i8, y: i8) -> Input {
    Input { steer: Steer::Keys { x, y, slow: false }, ..REST }
}

fn to(x: i32, y: i32) -> Input {
    Input { steer: Steer::To(Place::units(x, y)), ..REST }
}

/// Goes on by `count` steps with the same input, and gathers what happened.
fn steps(game: &mut Game, input: Input, count: u32) -> Vec<Event> {
    (0..count).flat_map(|_| game.step(input)).collect()
}

/// A stage alone, with its card just gone.
fn begun(stage: u8, speed: Speed) -> Game {
    let mut game = Game::new(one(stage, speed), Help::default(), 7).expect("a stage");
    steps(&mut game, REST, OPENING);
    game
}

/// A stage in which nothing comes: its only drone waits for longer than any
/// test looks.
fn quiet(stage: u8) -> Game {
    let mut game = begun(stage, Speed::Normal);
    game.drones.truncate(1);
    game.drones[0].flight = Flight::Waits { group: 0, steps: u16::MAX };
    game
}

/// Puts a drone that hangs still at a place into the field, and answers its
/// number. It has no seat, so it is there until the next whole step: this is
/// for tests of what meets it.
fn hang(game: &mut Game, kind: Kind, x: i32, y: i32) -> usize {
    let mut drone = Drone::of_seat(kind, 0, Flight::InPlace { leaves: None });
    drone.seat = None;
    drone.place = Place::units(x, y);
    drone.before = drone.place;
    game.drones.push(drone);
    game.drones.len() - 1
}

/// Does `work` for every number below `count` on all processors, and answers
/// what came of each in their order.
fn each<T: Send>(count: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let some = || {
        let numbers = std::iter::repeat_with(|| next.fetch_add(1, Ordering::Relaxed));
        numbers.take_while(|&number| number < count).map(|number| (number, work(number))).collect()
    };
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    let mut all: Vec<(usize, T)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..workers).map(|_| scope.spawn(some)).collect();
        let done = |worker: std::thread::ScopedJoinHandle<'_, Vec<(usize, T)>>| {
            worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        };
        workers.into_iter().flat_map(done).collect()
    });
    all.sort_unstable_by_key(|&(number, _)| number);
    all.into_iter().map(|(_, came)| came).collect()
}

/// A shot at a place, on its way straight down.
fn shot(x: i32, y: i32) -> Shot {
    Shot::new(Place::units(x, y), Place { x: 0, y: 277 })
}
