// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a step costs at its worst.

use std::time::{Duration, Instant};

use super::*;
use crate::rules::ball::MOST_BALLS;
use crate::rules::fall::Fall;

/// How many steps are measured of each kind.
const ROUNDS: u32 = 100_000;

/// A game on a wall of `rows` with 9 balls that `lay` lays, whose ways are
/// apart.
fn full(rows: &[&str], lay: impl Fn(i32) -> Ball) -> Game {
    let full = wall(rows);
    let choice = Choice::Level { number: 24, speed: Speed::Fast };
    let mut game = Game::new(choice, Help::default(), 1).expect("a level");
    game.bricks = Bricks::of(&full);
    game.wall = full;
    game.balls = (0..MOST_BALLS as i32).map(lay).collect();
    game
}

fn ball(number: i32, at: Point, way: Way) -> Ball {
    let paddle = &level(1).paddle;
    Ball { at, way, rest: None, ..Ball::new(number as u32, paddle) }
}

/// Measures the step of `game` over and over, says how long it takes, and
/// answers the time that 99 of 100 stay under.
fn measure(what: &str, game: &Game) -> Duration {
    let mut times: Vec<Duration> = (0..ROUNDS)
        .map(|_| {
            let mut game = game.clone();
            let began = Instant::now();
            let events = game.step(Input::default()).count();
            let took = began.elapsed();
            assert!(events >= MOST_BALLS, "every ball hits something: {events}");
            took
        })
        .collect();
    times.sort_unstable();
    let of_100 = |share: usize| times[times.len() * share / 100];
    println!("{what}: {:?} in the middle, 99 of 100 under {:?}", of_100(50), of_100(99));
    of_100(99)
}

#[test]
#[ignore = "a measurement, run by hand in release"]
fn a_step_with_everything_at_once_takes_under_20_microseconds() {
    // 224 bricks, a fall of 20, and 9 balls that each break a brick, after
    // which each looks for what is loose.
    let rows = ["titititititititi", "itititititititit"].repeat(7);
    let mut hits =
        full(&rows, |number| ball(number, point(30 + 50 * number, 375), Way::up(number * 70)));
    assert_eq!(hits.bricks.which(|_| true).len(), CELLS);
    for cell in (0..CELLS).map(Cell::at) {
        hits.bricks.hit(cell);
    }
    let clay = Brick { material: Material::Clay, cracked: false };
    hits.falls = vec![Fall::new(99, (0..20).map(|index| (Cell::at(index), clay)).collect())];
    assert!(measure("9 balls hit 224 bricks", &hits) < Duration::from_micros(20));

    // 9 balls touch the paddle, and for each a way to the last brick is
    // looked for in vain.
    let mut rows = ["i.i.i.i.i.i.i.i."; 14];
    rows[0] = "c.i.i.i.i.i.i.i.";
    let mut last =
        full(&rows, |number| ball(number, point(360 + 10 * number, 547), Way::up(0).off(false)));
    last.unhit = 15 * STEPS;
    assert!(measure("9 balls look for the last brick", &last) < Duration::from_micros(200));

    let began = Instant::now();
    for _ in 0..ROUNDS {
        std::hint::black_box(hits.seen());
    }
    println!("what is seen: {:?}", began.elapsed() / ROUNDS);
}
