// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Games and results for the previews and the tests. The games are played by
//! the rules' own test player.

use std::sync::Arc;

use dukui::prelude::*;

use crate::kept::{Figure, Results};
use crate::rules::seen::{Brought, Seen};
use crate::rules::tests::player::{Hands, Player, THINKS};
use crate::rules::{Boss, Choice, Game, Help, Input, STEPS, Speed, Status};
use crate::stages;

pub(crate) const STAGES: Choice = Choice::Stages { from: 1, speed: Speed::Normal };

/// The stage alone, at Normal speed.
pub(crate) fn alone(stage: u8) -> Choice {
    Choice::One { stage, speed: Speed::Normal }
}

pub(super) fn december(day: u8) -> Date {
    Date::new(2026, 12, day).expect("the day is one there is")
}

pub(crate) fn game(choice: Choice) -> Game {
    Game::new(choice, Help::default(), 7).expect("the choice is one there is")
}

/// What a game shows that ended at `stage` with `points`.
fn seen(stage: u8, points: u32, minutes: u64) -> Seen {
    let mut seen = game(STAGES).seen();
    (seen.stage, seen.score, seen.played_ms) = (stage, points, minutes * 60_000);
    seen
}

/// The results after some games of all stages, the best of 9,870 points.
pub(super) fn few_results() -> Results {
    let mut results = Results::default();
    let points = [420, 1310, 980, 2240, 760, 3180, 2650, 4120, 1870, 5230, 4480, 6010, 3950, 9870];
    for (day, points) in (1..).zip(points) {
        let seen = seen((points / 900 + 1) as u8, points, u64::from(points) / 700 + 1);
        results.record(&seen, STAGES, december(day));
    }
    results
}

/// The same with three better games, and a sky of eleven figures, five of
/// them in gold.
pub(super) fn results() -> Results {
    let mut results = few_results();
    for (day, points) in [(18, 31_060), (21, 42_180), (23, 27_940)] {
        results.record(&seen(11, points, 14), STAGES, december(day));
    }
    let gold = [1, 2, 4, 6, 9];
    let best = [2310, 2980, 0, 3420, 0, 0, 4150, 0, 0, 0, 0];
    let figure = |(stage, best)| Figure { stage, gold: gold.contains(&stage), best };
    results.sky = (1..=11).zip(best).map(figure).collect();
    results.unaided.stages = 42;
    results.reached = 12;
    results
}

/// The results with the whole sky, after which there is Endless.
pub(super) fn whole_sky() -> Results {
    let mut results = results();
    let brought = Brought { accuracy: 80, points: 800, none_lost: 500 };
    for stage in 1..=stages::COUNT {
        let none_lost = if stage % 3 > 0 { brought.none_lost } else { 0 };
        let brought = Some(Brought { none_lost, ..brought });
        results.stage_cleared(&Seen { brought, ..seen(stage, 0, 1) });
    }
    results
}

/// A game of `choice` that goes on until `is_there`, or three minutes.
pub(crate) fn played(choice: Choice, is_there: impl Fn(&Game) -> bool) -> Arc<Game> {
    played_from(7, choice, is_there)
}

/// The same with the chances that follow from `seed`.
pub(crate) fn played_from(
    seed: u64,
    choice: Choice,
    is_there: impl Fn(&Game) -> bool,
) -> Arc<Game> {
    let mut game = Game::new(choice, Help::default(), seed).expect("the choice is one there is");
    let mut player = Player::new(Hands::Practiced, seed);
    for _ in 0..180 * STEPS / THINKS {
        if is_there(&game) || matches!(game.status(), Status::Over(_)) {
            break;
        }
        let input = player.plays(&game);
        for _ in 0..THINKS {
            game.step(input).for_each(drop);
        }
    }
    Arc::new(game)
}

/// The same game, over: its ship does nothing until the last one is lost.
pub(crate) fn over(game: &Game) -> Arc<Game> {
    let mut game = game.clone();
    for _ in 0..600 * STEPS {
        if matches!(game.status(), Status::Over(_)) {
            break;
        }
        game.step(Input::default()).for_each(drop);
    }
    Arc::new(game)
}

/// A stage that was cleared alone.
pub(super) fn cleared(stage: u8) -> Arc<Game> {
    played(alone(stage), |_| false)
}

/// The first stage, cleared a second ago, with the second one to come.
pub(super) fn between() -> Arc<Game> {
    let mut game = Game::clone(&played(STAGES, |game| game.status() == Status::Cleared));
    for _ in 0..STEPS {
        game.step(Input::default()).for_each(drop);
    }
    Arc::new(game)
}

/// The first stage half a second before its last ship is lost, which took
/// less than a minute.
pub(super) fn nearly_lost() -> Arc<Game> {
    let mut game = game(STAGES);
    let mut before = std::collections::VecDeque::new();
    while !matches!(game.status(), Status::Over(_)) {
        before.push_back(game.clone());
        if before.len() > STEPS as usize / 2 {
            before.pop_front();
        }
        game.step(Input::default()).for_each(drop);
    }
    assert!(game.seen().played_ms < 60_000, "{} ms", game.seen().played_ms);
    Arc::new(before.pop_front().unwrap_or(game))
}

/// The middle of the stage Chevron: half of its stars are lit, some drones
/// dive, and shots are on their way.
pub(crate) fn flown() -> Arc<Game> {
    let is_busy = |game: &Game| {
        let seen = game.seen();
        let lit = seen.stars.iter().filter(|star| star.lit).count();
        lit >= 7 && seen.shots.len() > 2 && !seen.powers.is_empty()
    };
    let game = played_from(43, Choice::Stages { from: 12, speed: Speed::Normal }, is_busy);
    assert!(is_busy(&game) && game.seen().stage == 12, "another seed has such a moment");
    game
}

/// A game of more than a minute, which is in stage 12.
pub(super) fn long_game() -> Arc<Game> {
    let is_there = |game: &Game| {
        let seen = game.seen();
        seen.stage == 12 && seen.played_ms > 60_000 && game.status() == Status::Playing
    };
    played(Choice::Stages { from: 6, speed: Speed::Normal }, is_there)
}

/// A game that was lost in the third stage.
pub(super) fn lost() -> Arc<Game> {
    over(&played(STAGES, |game| game.seen().stage == 3))
}

/// The fight against `boss`, with a quarter of it gone.
pub(crate) fn fight(boss: Boss) -> Arc<Game> {
    let stage = match boss {
        Boss::Lantern => 5,
        Boss::Loom => 10,
        Boss::Orrery => 15,
        Boss::Zenith => 20,
    };
    let is_there = |game: &Game| {
        game.seen().boss.is_some_and(|boss| {
            let left: u32 = boss.parts.iter().map(|part| u32::from(part.left)).sum();
            let of: u32 = boss.parts.iter().map(|part| u32::from(part.of)).sum();
            4 * left <= 3 * of && game.seen().shots.len() > 3
        })
    };
    played(alone(stage), is_there)
}
