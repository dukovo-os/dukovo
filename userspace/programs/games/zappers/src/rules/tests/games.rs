// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Thousands of seeded games to their ends by a player who does whatever
//! comes to mind, with what must always hold checked after every step; a
//! hundred games whose ends stand in a file; and what a step costs.

use std::time::Instant;

use dukui::Random;

use super::*;
use crate::rules::hits::MOST_BOLTS;
use crate::rules::ship::Ship;
use crate::stages::{self, MOST_SEATS};

/// The games played: all of them in a release build, and few in a debug
/// build, which is many times slower.
const GAMES: usize = if cfg!(debug_assertions) { 120 } else { 10_000 };
/// The most shots there may be at once. The most there ever were is 42.
const SHOTS: usize = 60;
/// The steps after which a game without an end is stuck: an hour.
const LONGEST: u32 = 3600 * STEPS;

/// A player who does whatever comes to mind.
pub(super) struct Whims {
    random: Random,
    input: Input,
    /// The steps for which it does the same.
    left: u32,
}

impl Whims {
    pub(super) fn new(seed: u64) -> Whims {
        Whims { random: Random::from_seed(seed ^ 0x5eed), input: Input::default(), left: 0 }
    }

    pub(super) fn next(&mut self) -> Input {
        if self.left > 0 {
            self.left -= 1;
            return self.input;
        }
        let random = &mut self.random;
        self.left = 5 + random.below(90);
        let way = |random: &mut Random| random.below(3) as i8 - 1;
        let steer = match random.below(8) {
            0 => Steer::Still,
            1 | 2 => {
                Steer::To(Place::units(random.below(600) as i32 - 60, random.below(700) as i32))
            }
            _ => Steer::Keys { x: way(random), y: way(random), slow: random.below(6) == 0 },
        };
        self.input = Input {
            steer,
            fire: random.below(6) > 0,
            zap: random.below(4) == 0,
            go_on: random.below(4) == 0,
        };
        self.input
    }
}

/// The way to play of game `number`, over all choices, speeds and help.
pub(super) fn choice(number: u64) -> (Choice, Help) {
    let speed = [Speed::Relaxed, Speed::Normal, Speed::Fast][number as usize % 3];
    let stage = (number / 3 % u64::from(stages::COUNT)) as u8 + 1;
    let choice = match number % 7 {
        0..4 => one(stage, speed),
        4 | 5 => Choice::Stages { from: stage, speed },
        _ => Choice::Endless { speed },
    };
    let help = match number % 11 {
        0 => Help { speed: 60 + (number % 41) as u8, ..Help::default() },
        1 => Help { ships: 9, ..Help::default() },
        2 => Help { fire_by_itself: true, ..Help::default() },
        // Without an end but for a stage alone.
        3 if matches!(choice, Choice::One { .. }) => Help { nothing_hits: true, ..Help::default() },
        _ => Help::default(),
    };
    (choice, help)
}

/// What must hold after every step.
fn check(game: &Game, score: u32) {
    assert!(game.score >= score, "points never fall");
    assert!(game.shots.len() <= SHOTS, "{} shots", game.shots.len());
    assert!(game.bolts.len() <= MOST_BOLTS);
    assert!(game.meter <= 24 && game.ships <= game.most_ships());
    let ship = game.ship.place;
    assert!((Ship::FROM.x..=Ship::TO.x).contains(&ship.x), "{ship:?}");
    assert!((Ship::FROM.y..=Ship::TO.y).contains(&ship.y), "{ship:?}");
    let mut seats = [false; MOST_SEATS];
    for drone in &game.drones {
        assert!(drone.place.is_near() && drone.hits > 0);
        let Some(seat) = drone.seat else {
            assert!(drone.is_diving(), "one without a place only dives");
            continue;
        };
        let taken = &mut seats[usize::from(seat)];
        assert!(!*taken, "two drones have the place {seat}");
        *taken = true;
    }
}

/// Plays game `number` to its end, and answers it with the steps it took and
/// the most shots there were.
fn play(number: usize) -> (Game, u32, usize) {
    let (choice, help) = choice(number as u64);
    let mut game = Game::new(choice, help, number as u64).expect("a stage");
    let mut whims = Whims::new(number as u64);
    let (mut score, mut most) = (0, 0);
    for step in 1..=LONGEST {
        let last = game.step(whims.next()).last();
        check(&game, score);
        score = game.score;
        most = most.max(game.shots.len());
        if let Status::Over(ending) = game.status() {
            assert_eq!(last, Some(Event::Ended(ending)));
            return (game, step, most);
        }
    }
    panic!("game {number} has no end");
}

#[test]
fn seeded_games_come_to_an_end_and_keep_what_must_always_hold() {
    let ends = each(GAMES, |number| {
        let (game, steps, shots) = play(number);
        (game.status(), steps, shots, game.stage.number, game.round)
    });
    let cleared = ends.iter().filter(|end| end.0 == Status::Over(Ending::Cleared)).count();
    assert!(cleared > GAMES / 50 && cleared < GAMES, "{cleared} of {GAMES} were cleared");
    let steps: u64 = ends.iter().map(|end| u64::from(end.1)).sum();
    let shots = ends.iter().map(|end| end.2).max();
    println!("{GAMES} games, {cleared} cleared, {steps} steps, {shots:?} shots at most");
}

/// A number that changes with any part of a game: FNV-1a of it as kept.
fn sum(game: &Game) -> u64 {
    let kept = serde_json::to_vec(game).expect("a game can be kept");
    kept.iter().fold(0xcbf2_9ce4_8422_2325, |sum, &byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[test]
fn a_hundred_recorded_games_end_as_they_did() {
    let games = each(100, |number| {
        let (game, steps, _) = play(number);
        let stage = game.stage.number;
        format!("{number} {steps} {stage} {} {} {:016x}", game.round, game.score, sum(&game))
    });
    let file = include_str!("games.txt");
    // Its first lines say whose it is and what each column holds.
    let (head, was): (Vec<&str>, Vec<&str>) = file.lines().partition(|line| line.starts_with('#'));
    if std::env::var_os("ZAPPERS_BLESS").is_some() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/rules/tests/games.txt");
        let games: Vec<&str> = games.iter().map(String::as_str).collect();
        let lines = [head, games].concat().join("\n") + "\n";
        std::fs::write(path, lines).expect("the file can be written");
        return;
    }
    assert_eq!(games.len(), was.len());
    for (is, was) in games.iter().zip(was) {
        assert_eq!(is, was, "ZAPPERS_BLESS=1 records them anew when the rules changed");
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "a debug build is many times slower")]
fn a_step_with_26_drones_40_shots_and_a_zap_costs_less_than_20_microseconds() {
    let number = (1..=stages::COUNT)
        .find(|&number| stages::stage(number).is_ok_and(|stage| stage.seats.len() == MOST_SEATS))
        .expect("a full figure");
    let mut game = begun(number, Speed::Fast);
    game.set_help(Help { nothing_hits: true, ..Help::default() });
    steps(&mut game, REST, 9 * STEPS);
    game.groups.0 = game.groups.1;
    assert_eq!(game.drones.len(), MOST_SEATS);
    while game.shots.len() < 40 {
        let at = game.shots.len() as i32;
        game.shots.push(shot(20 + 40 * (at % 11), 300 + 7 * at));
    }
    game.powers.take(Power::Fan);
    game.meter = 24;
    let cost = |input: Input| {
        let mut times: Vec<u128> = (0..2_000)
            .map(|_| {
                let mut game = game.clone();
                let begun = Instant::now();
                let events = game.step(input).count();
                let time = begun.elapsed().as_nanos();
                assert!(events > 0);
                time
            })
            .collect();
        times.sort_unstable();
        times[times.len() / 2]
    };
    let (zap, fire) = (cost(Input { zap: true, ..FIRE }), cost(FIRE));
    println!("a step costs {fire} ns, and with a Zap {zap} ns");
    assert!(zap < 20_000, "{zap} ns");
}
