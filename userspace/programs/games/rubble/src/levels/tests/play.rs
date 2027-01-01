// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Every level played at every speed by a player that looks at no brick,
//! which therefore needs longer than a person who aims.

use super::*;
use crate::rules::tests::player::Player;
use crate::rules::{Choice, Event, Game, Help, STEPS, Speed, Status};

/// The games on each level and their speeds; a debug build is many times
/// slower.
const SEEDS: u64 = if cfg!(debug_assertions) { 1 } else { 50 };
const SPEEDS: &[Speed] = if cfg!(debug_assertions) { &[Speed::Normal] } else { &Speed::ALL };
/// The longest a level may take at the normal speed: six minutes.
const LONGEST: u32 = 6 * 60 * STEPS;
/// The longest that a player waits for the next hit in a game, in the middle
/// of all games on a level at the normal speed. A brick that holds by itself
/// in a corner makes it longer, and more so one that takes two hits.
const LONGEST_WAIT: u32 = 22 * STEPS;
/// The longest that all balls may touch neither the paddle nor a brick that
/// breaks: ten seconds until the rule for circles, and five with it.
const ASTRAY: u32 = 15 * STEPS;

/// How the games on one level went.
#[derive(Default)]
struct Row {
    name: String,
    bricks: usize,
    /// The steps of each game, the shortest first.
    steps: Vec<u32>,
    /// The longest wait for a hit in each game, the shortest first.
    waits: Vec<u32>,
    fallen: u32,
    largest: u32,
    astray: u32,
    /// The lives that a player loses who misses one ball in twenty.
    lost: usize,
}

/// A game that was played on one level.
struct Played {
    game: Game,
    steps: u32,
    /// The longest that no ball hit a brick.
    wait: u32,
    astray: u32,
    lost: usize,
}

/// The longest a level may take at `speed`, at which a ball needs so much
/// longer for the same way.
fn longest(speed: Speed) -> u32 {
    LONGEST * Speed::Normal.units() as u32 / speed.units() as u32
}

/// Plays level `number` until it is cleared.
fn play(number: u8, speed: Speed, seed: u64, misses: u32) -> Played {
    let help = Help { lives: 9, ..Help::default() };
    let choice = Choice::Level { number, speed };
    let mut game = Game::new(choice, help, seed).expect("a level");
    let mut player = Player::new(seed, misses);
    let (mut steps, mut hit, mut wait, mut astray, mut lost) = (0, 0, 0, 0, 0);
    while steps < longest(speed) && !matches!(game.status(), Status::Over(_)) {
        let input = player.plays(&game);
        for event in game.step(input) {
            match event {
                Event::Broke { .. } | Event::Cracked { .. } => hit = steps,
                Event::LostLife { .. } => lost += 1,
                _ => {}
            }
        }
        wait = wait.max(steps - hit);
        astray = astray.max(game.longest_astray());
        steps += 1;
    }
    Played { game, steps, wait, astray, lost }
}

fn plays(number: u8, speed: Speed, wall: &Wall) -> Row {
    let bricks = which(wall, Material::breaks).len();
    let mut row = Row { name: wall.name().to_owned(), bricks, ..Row::default() };
    for seed in 0..SEEDS {
        let Played { game, steps, wait, astray, .. } = play(number, speed, seed, 0);
        let seen = game.seen();
        assert_eq!(seen.left, 0, "level {number}, {speed:?}, seed {seed}: not cleared in time");
        assert!(astray <= ASTRAY, "level {number}, {speed:?}, seed {seed}: {astray} steps astray");
        row.steps.push(steps);
        row.waits.push(wait);
        row.fallen += seen.fallen;
        row.largest = row.largest.max(seen.largest_fall);
        row.astray = row.astray.max(astray);
        row.lost += play(number, speed, seed, 20).lost;
    }
    row.steps.sort_unstable();
    row.waits.sort_unstable();
    row
}

#[test]
fn every_level_is_cleared_in_six_minutes_without_long_waits_at_every_speed() {
    for &speed in SPEEDS {
        plays_all(speed);
    }
}

/// Plays every level at `speed` and prints how it went.
fn plays_all(speed: Speed) {
    let rows: Vec<Row> = std::thread::scope(|scope| {
        let threads: Vec<_> =
            all().map(|(number, wall)| scope.spawn(move || plays(number, speed, &wall))).collect();
        threads.into_iter().map(|thread| thread.join().expect("cleared")).collect()
    });
    let seconds = |steps: u32| f64::from(steps) / f64::from(STEPS);
    let middle = |steps: &[u32]| steps[steps.len() / 2];
    println!("{speed:?}");
    println!(
        "level            bricks  median s  worst s  wait s  fallen %  largest  astray s  lives lost"
    );
    for (row, number) in rows.iter().zip(1..) {
        let share = f64::from(row.fallen) * 100.0 / (row.bricks as f64 * SEEDS as f64);
        println!(
            "{number:2} {:13} {:6} {:9.0} {:8.0} {:7.0} {share:9.0} {:8} {:9.1} {:11.1}",
            row.name,
            row.bricks,
            seconds(middle(&row.steps)),
            seconds(row.steps[row.steps.len() - 1]),
            seconds(middle(&row.waits)),
            row.largest,
            seconds(row.astray),
            row.lost as f64 / SEEDS as f64,
        );
        let most = row.bricks as u32 * 3 / 4;
        assert!(row.largest <= most, "level {number}: a fall of {}", row.largest);
        // The few games of a debug build say nothing about most games.
        if cfg!(debug_assertions) {
            continue;
        }
        assert!(share >= 10.0, "level {number}: walls should fall");
        let wait = middle(&row.waits);
        assert!(speed != Speed::Normal || wait <= LONGEST_WAIT, "level {number}: {wait} steps");
    }
}
