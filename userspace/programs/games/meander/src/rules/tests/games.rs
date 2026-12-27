// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Thousands of seeded games by a simple player, with the rules' promises
//! checked after every move. Each is played twice, the second time kept with
//! serde half way.

use std::collections::HashSet;

use crate::rules::Help;
use dukui::Random;
use dukui::time::Date;

use crate::mazes::COUNT;
use crate::rules::{BoardSize, Choice, Direction, Edges, Event, Game, Player, Speed, Status, Tile};

/// The games played: all of them in a release build, and in a debug build,
/// which is many times slower, one of every choice.
const GAMES: u64 = if cfg!(debug_assertions) { 80 } else { 10_000 };
/// The moves a game is followed for.
const MOVES: u32 = if cfg!(debug_assertions) { 60 } else { 300 };

/// The way to play of game `number`, over all choices and mazes.
fn choice(number: u64) -> Choice {
    let day = Date::new(2026, 12, 26).expect("a day").plus_days((number / 80) as i64);
    let speeds = [Speed::Relaxed, Speed::Normal, Speed::Fast];
    let sizes = [BoardSize::Small, BoardSize::Medium, BoardSize::Large];
    let kind = (number % 80) as usize;
    match kind {
        0..18 => Choice::Classic {
            size: sizes[kind % 3],
            edges: [Edges::Walls, Edges::WrapAround][kind / 3 % 2],
            speed: speeds[kind / 6],
        },
        18..78 => Choice::Maze {
            number: ((kind - 18) % usize::from(COUNT)) as u8 + 1,
            speed: speeds[(kind - 18) / 20],
        },
        78 => Choice::Today { day },
        _ => Choice::Two,
    }
}

/// The turn of a player who goes the shortest free way to the berry, and
/// keeps to ways with room for the whole snake when there are any.
fn steer(game: &Game, number: usize) -> Direction {
    let snake = &game.snakes[number];
    let head = snake.head();
    let mut places = vec![false; game.board.len() * 2];
    for other in &game.snakes {
        for (place, taken) in places.iter_mut().zip(other.places(&game.board, true)) {
            *place |= taken;
        }
    }
    let taken = |index: usize, under: bool| places[index * 2 + usize::from(under)];
    game.board
        .ways(head.cell, head.heading)
        .filter_map(|way| {
            let to = game.board.go(head.cell, way, snake.eaten).ok()?;
            if taken(game.board.index(to), game.board.tile(to).under(way)) {
                return None;
            }
            let reach = game.board.reach(to, way, snake.eaten, &taken);
            let cramped = reach.iter().flatten().count() < snake.body.len();
            let far = game.berry.and_then(|berry| reach[game.board.index(berry)]);
            Some(((cramped, far.unwrap_or(u32::MAX)), way))
        })
        .min_by_key(|&(rank, _)| rank)
        .map_or(head.heading, |(_, way)| way)
}

/// What must hold after every move.
fn check(game: &Game, events: &[Event], score: u32) {
    let board = &game.board;
    let mut lain = HashSet::new();
    for (number, snake) in game.snakes.iter().enumerate() {
        for part in &snake.body {
            let tile = board.tile(part.cell);
            assert!(!matches!(tile, Tile::Hedge | Tile::Water | Tile::Stone | Tile::Lamp));
            if let Tile::Gate(after) = tile {
                assert!(snake.eaten >= u32::from(after));
            }
            // A round that ends leaves both snakes where they were.
            assert!(lain.insert((part.cell.x, part.cell.y, part.under)), "{number}: {part:?}");
        }
        for (part, behind) in snake.body.iter().zip(snake.body.iter().skip(1)) {
            assert_eq!(board.next(behind.cell, part.heading), Some(part.cell));
        }
    }
    if let Some(berry) = game.berry {
        assert_eq!(board.tile(berry), Tile::Ground);
        assert!(!lain.contains(&(berry.x, berry.y, false)));
    }
    assert!(game.score >= score);
    if matches!(game.choice, Choice::Classic { .. } | Choice::Today { .. }) {
        let snake = &game.snakes[0];
        assert_eq!(snake.body.len() as u32, 4 + snake.eaten);
    }
    for &event in events {
        match event {
            Event::BerryCame(cell) => {
                let head = game.snakes[0].head();
                let eaten = game.snakes.iter().map(|s| s.eaten).max().unwrap_or(0);
                let reached = game.snakes.iter().any(|snake| {
                    let head = snake.head();
                    board.reach(head.cell, head.heading, eaten, &|_, _| false)[board.index(cell)]
                        .is_some()
                });
                assert!(reached, "a berry out of reach of {head:?}");
            }
            Event::GoldenCame { cell, moves } => {
                let snake = &game.snakes[0];
                let head = snake.head();
                let body = snake.places(board, false);
                let reach = board.reach(head.cell, head.heading, snake.eaten, &|index, under| {
                    body[index * 2 + usize::from(under)]
                });
                assert!(reach[board.index(cell)].is_some_and(|far| far <= moves));
            }
            _ => {}
        }
    }
}

/// Plays game `number`, kept and read back after `keep` moves.
fn play(number: u64, keep: Option<u32>) -> (Game, u32) {
    let mut game = Game::new(choice(number), Help::default(), number).expect("a game");
    let mut whim = Random::from_seed(!number);
    let mut moves = 0;
    while moves < MOVES {
        match game.status {
            Status::Over(_) => break,
            Status::Cleared | Status::RoundOver(_) => {
                assert_eq!(game.go_on(), Ok(true));
            }
            Status::Waiting | Status::Playing => {}
        }
        for (snake, player) in (0..game.snakes.len()).zip([Player::Leaf, Player::River]) {
            // Now and then a turn on a whim, so that games end in many ways.
            let way = if whim.below(30) == 0 {
                Direction::ALL[whim.below(4) as usize]
            } else {
                steer(&game, snake)
            };
            game.turn(player, way);
        }
        if game.status == Status::Waiting {
            // The way the snake goes already starts it.
            game.turn(Player::Leaf, game.snakes[0].head().heading);
        }
        let score = game.score;
        let events = game.step();
        check(&game, &events, score);
        moves += 1;
        if keep == Some(moves) {
            let kept = serde_json::to_string(&game).expect("kept");
            game = serde_json::from_str(&kept).expect("read back");
        }
    }
    (game, moves)
}

#[test]
fn seeded_games_keep_the_rules_promises_and_come_out_the_same_when_kept() {
    let mut eaten = 0;
    for number in 0..GAMES {
        let (game, moves) = play(number, None);
        assert_eq!(play(number, Some(moves / 2 + 1)).0, game, "game {number}");
        eaten += game.berries;
    }
    assert!(u64::from(eaten) > GAMES * 2, "the player eats: {eaten}");
}
