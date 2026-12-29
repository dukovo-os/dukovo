// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Thousands of seeded games by a simple player who misses a ball now and
//! then, with the rules' promises checked after the steps. Each is played
//! twice, the second time kept with serde at some step.

use super::player::Player;
use super::*;
use crate::levels::COUNT;
use crate::rules::ball::MOST_BALLS;
use crate::rules::capsule::MOST_CAPSULES;
use crate::walls::Cells;

/// The games played to their end: all of them in a release build, and in a
/// debug build, which is many times slower, one of every level.
const GAMES: u64 = if cfg!(debug_assertions) { 24 } else { 10_000 };
/// The steps a game is followed for, which few games in a release build get
/// to.
const MOST: u32 = if cfg!(debug_assertions) { 40 * STEPS } else { 1200 * STEPS };

/// The game of `number`, over all levels, speeds and kinds of help.
fn begin(number: u64) -> Game {
    let speed = [Speed::Relaxed, Speed::Normal, Speed::Fast][(number / 24 % 3) as usize];
    let level = (number % u64::from(COUNT)) as u8 + 1;
    let choice = match number / 72 % 3 {
        0 => Choice::Journey { level, speed },
        1 => Choice::Level { number: level, speed },
        _ => {
            let wall = Box::new(crate::levels::level(level).expect("a level"));
            Choice::Wall { wall, speed }
        }
    };
    let help = match number / 24 % 16 {
        15 => Help { wide_paddle: true, speed: 80, ..Help::default() },
        _ => Help::default(),
    };
    Game::new(choice, help, number).expect("a game")
}

/// What must hold after every step.
fn check(game: &Game, before: &Game, falling: Cells) {
    assert!(game.score >= before.score, "points are never taken away");
    assert!(game.balls.len() <= MOST_BALLS && game.capsules.len() <= MOST_CAPSULES);
    for ball in &game.balls {
        assert!(ball.is_in_field(), "{ball:?}");
    }
    assert!(game.bricks.loose().is_empty(), "every brick holds");
    let standing = game.bricks.which(|_| true);
    assert!(standing.and(falling).is_empty(), "or it falls");
    if game.score != before.score {
        // The rubble on the ground is of what neither stands nor falls.
        let still = standing.len() + falling.len();
        assert_eq!(game.seen().gone.len(), game.wall.bricks().count() - still);
    }
    if game.level == before.level {
        // Nothing vanishes: what doesn't stand was hit, fell or falls.
        let gone = game.wall.bricks().count() - standing.len();
        let hit_or_fell = game.broken - before.broken + game.fallen - before.fallen;
        let gone_before = game.wall.bricks().count() - before.bricks.which(|_| true).len();
        assert_eq!(gone - gone_before, hit_or_fell as usize);
    }
}

/// Plays game `number`, kept and read back after `keep` steps, and answers
/// it with the steps it took.
fn play(number: u64, keep: Option<u32>, checked: bool) -> (Game, u32) {
    let mut game = begin(number);
    let mut player = Player::new(number, 4);
    let mut steps = 0;
    let mut before = game.clone();
    while steps < MOST && !matches!(game.status(), Status::Over(_)) {
        if game.status() == Status::Cleared {
            assert!(game.go_on());
        }
        let input = player.plays(&game);
        let events = game.step(input).count();
        steps += 1;
        if checked && (events > 0 || steps % 64 == 0) {
            let falls = game.falls.iter().flat_map(|fall| &fall.bricks);
            check(&game, &before, falls.map(|(cell, _)| *cell).collect());
            before = game.clone();
        }
        // Also where it waits for the person, which is when most are kept.
        if keep == Some(steps) || checked && events > 0 && game.status() != Status::Playing {
            let kept = serde_json::to_string(&game).expect("kept");
            let read: Game = serde_json::from_str(&kept).expect("read back");
            assert_eq!(read, game);
            game = read;
        }
    }
    (game, steps)
}

#[test]
fn seeded_games_keep_the_rules_promises_and_come_out_the_same_when_kept() {
    let threads = std::thread::available_parallelism().map_or(1, |count| count.get() as u64);
    let some = |thread: u64| {
        let mut whim = Random::from_seed(thread);
        let (mut over, mut fallen) = (0, 0);
        for number in (thread..GAMES).step_by(threads as usize) {
            let (game, steps) = play(number, None, true);
            let keep = 1 + whim.below(steps);
            assert_eq!(play(number, Some(keep), false), (game.clone(), steps), "game {number}");
            over += u64::from(matches!(game.status(), Status::Over(_)));
            fallen += u64::from(game.fallen);
        }
        (over, fallen)
    };
    let (over, fallen) = std::thread::scope(|scope| {
        let threads: Vec<_> =
            (0..threads).map(|thread| scope.spawn(move || some(thread))).collect();
        threads
            .into_iter()
            .map(|thread| thread.join().expect("no promise broken"))
            .fold((0, 0), |all, some| (all.0 + some.0, all.1 + some.1))
    });
    assert!(fallen > GAMES, "walls fall: {fallen}");
    assert!(cfg!(debug_assertions) || over == GAMES, "each came to its end: {over}");
}
