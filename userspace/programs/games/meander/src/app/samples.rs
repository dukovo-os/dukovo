// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Games and results for the previews and the tests.

use std::collections::VecDeque;
use std::sync::Arc;

use dukui::prelude::*;

use crate::kept::{Day, Results};
use crate::rules::seen::Seen;
use crate::rules::{
    BoardSize, Cell, Choice, Direction, Edges, Game, Help, Player, Speed, Status, Tile,
};

pub(super) const CLASSIC: Choice =
    Choice::Classic { size: BoardSize::Medium, edges: Edges::Walls, speed: Speed::Normal };

pub(super) fn december(day: u8) -> Date {
    Date::new(2026, 12, day).expect("the day is one there is")
}

pub(super) fn game(choice: Choice) -> Game {
    Game::new(choice, Help::default(), 7).expect("the choice is one there is")
}

/// What a game with these numbers shows at its end.
fn seen(points: u32, length: usize, berries: u32, golden: u32, seconds: u64) -> Seen {
    let mut seen = game(CLASSIC).seen();
    let part = seen.snakes[0].parts[0];
    seen.snakes[0].parts = vec![part; length];
    (seen.score, seen.berries, seen.golden_eaten) = (points, berries, golden);
    seen.played_ms = seconds * 1000;
    seen
}

/// The results after some games in Classic, a few of them small ones.
pub(super) fn few_results() -> Results {
    let mut results = Results::default();
    for (day, berries) in (1..=14).zip([12, 31, 24, 45, 8, 52, 38, 61, 27, 44, 70, 36, 58, 49]) {
        let berries_and_start = berries as usize + 4;
        let points = 10 * berries;
        let game = seen(points, berries_and_start, berries, berries / 8, u64::from(berries) * 5);
        results.record(&game, CLASSIC, december(day));
    }
    results
}

/// The same with three better gardens, some days, and the mazes up to the
/// twelfth.
pub(super) fn results() -> Results {
    let mut results = few_results();
    for (day, points, length) in [(12, 1310, 101), (19, 1480, 116), (20, 1270, 98)] {
        results.record(&seen(points, length, length as u32 - 4, 9, 440), CLASSIC, december(day));
    }
    let days = [1, 2, 4, 5, 6, 7, 8, 11, 12, 13, 15, 16, 18, 19, 20, 21, 23, 24];
    for (at, day) in (0..).zip(days) {
        let first = 250 + at * 37 % 400;
        results.days.push(Day { day: december(day), first, helped: false, best: None });
    }
    for number in 1..12 {
        results.maze_cleared(number, number == 7);
    }
    results.maze_best = vec![(Speed::Normal, 2310), (Speed::Relaxed, 1900)];
    results
}

/// The first turn of the shortest way over free cells from the head to the
/// berry, or any way that is free.
fn toward_the_berry(game: &Game) -> Option<Direction> {
    let seen = game.seen();
    let snake = seen.snakes.first()?;
    let head = snake.parts.first()?;
    let place = |cell: Cell| usize::from(cell.y) * usize::from(seen.columns) + usize::from(cell.x);
    let mut met: Vec<bool> = seen.tiles.iter().map(|tile| *tile != Some(Tile::Ground)).collect();
    for part in &snake.parts {
        met[place(part.cell)] = true;
    }
    let beside = |cell: Cell, way: Direction| {
        let (x, y) = match way {
            Direction::Up => (cell.x, cell.y.checked_sub(1)?),
            Direction::Down => (cell.x, cell.y + 1),
            Direction::Left => (cell.x.checked_sub(1)?, cell.y),
            Direction::Right => (cell.x + 1, cell.y),
        };
        (x < seen.columns && y < seen.rows).then_some(Cell { x, y })
    };
    let mut waiting = VecDeque::new();
    let mut free = None;
    for way in Direction::ALL {
        if let Some(cell) = beside(head.cell, way).filter(|cell| !met[place(*cell)]) {
            met[place(cell)] = true;
            waiting.push_back((cell, way));
            free = Some(way);
        }
    }
    while let Some((cell, first)) = waiting.pop_front() {
        if Some(cell) == seen.berry {
            return Some(first);
        }
        for way in Direction::ALL {
            if let Some(next) = beside(cell, way).filter(|next| !met[place(*next)]) {
                met[place(next)] = true;
                waiting.push_back((next, first));
            }
        }
    }
    free
}

/// A game of `choice`, played from berry to berry until it has `points` or
/// a maze, a round or the game is over.
pub(crate) fn played(choice: Choice, points: u32) -> Arc<Game> {
    let mut game = game(choice);
    for _ in 0..20_000 {
        let is_on = matches!(game.status(), Status::Playing | Status::Waiting);
        if !is_on || game.seen().score >= points {
            break;
        }
        if let Some(way) = toward_the_berry(&game) {
            let _ = game.turn(Player::Leaf, way);
        }
        game.step();
    }
    Arc::new(game)
}

/// The same game, over: its snake goes on until it runs into something.
pub(super) fn over(game: &Game) -> Arc<Game> {
    let mut game = game.clone();
    while matches!(game.status(), Status::Playing | Status::Waiting) {
        game.step();
    }
    Arc::new(game)
}
