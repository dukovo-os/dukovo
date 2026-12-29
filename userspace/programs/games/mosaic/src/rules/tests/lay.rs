// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Boards that need no guess, laid by the thousand and solved with proofs
//! alone. A debug build lays few of each size, a release build all 2,000,
//! and `cargo test --release -- --ignored --nocapture` prints how long they
//! take.

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use dukui::Random;

use super::super::lay;
use super::{Cell, Game, Kind, Size, State, Status};
use crate::solver::{Budget, Deducer, Known, View, prove};

static GO: AtomicBool = AtomicBool::new(false);

const BOARDS: u64 = if cfg!(debug_assertions) { 20 } else { 2000 };

/// Plays `game` from its first press with what the rules decide alone, to
/// the end. The mines found are kept, as the clearing of the board needs
/// them.
fn solve(game: &mut Game, start: Cell) {
    game.open(start);
    let grid = game.grid();
    let mut known = Vec::new();
    while game.status == Status::Playing {
        let mut view = View::from(&game.seen());
        for &at in &known {
            view.tiles[at] = Known::Mine;
        }
        let found = Deducer::next(&view, &mut Budget::new(u64::MAX, &GO));
        assert!(!found.is_empty(), "a guess is needed: {view:?}");
        for (at, mine) in found {
            assert_eq!(game.mines[at], mine);
            if mine {
                known.push(at);
            } else {
                game.open(grid.cell(at));
            }
        }
    }
    assert_eq!(game.status, Status::Won);
}

fn solved(size: Size, boards: u64) {
    let mut random = Random::from_seed(3);
    let grid = size.grid();
    for number in 0..boards {
        let start = grid.cell(random.below(grid.len() as u32) as usize);
        let mut game = Game::new(size, Kind::NoGuess, number, 0);
        game.lay(start, &GO);
        assert_eq!(game.kind, Kind::NoGuess, "board {number} of {size:?}");
        solve(&mut game, start);
    }
}

#[test]
fn small_boards_need_no_guess() {
    solved(Size::Small, BOARDS);
}

#[test]
fn medium_boards_need_no_guess() {
    solved(Size::Medium, BOARDS);
}

#[test]
fn large_boards_need_no_guess() {
    solved(Size::Large, BOARDS);
}

#[test]
fn boards_of_ones_own_at_their_limits_need_no_guess() {
    for (columns, rows, mines, boards) in
        [(5, 5, 6, BOARDS), (5, 24, 30, BOARDS / 10), (40, 24, 240, BOARDS / 100)]
    {
        solved(Size::Custom { columns, rows, mines }, boards.max(2));
    }
}

#[test]
fn what_is_proven_from_what_is_seen_is_enough_to_win() {
    for number in 0..20 {
        let mut game = Game::new(Size::Medium, Kind::NoGuess, number, 0);
        game.open(Cell { x: 8, y: 8 });
        while game.status == Status::Playing {
            let view = View::from(&game.seen());
            let proofs = prove(&view, &mut Budget::new(u64::MAX, &GO));
            let before = game.presses;
            for proof in proofs.iter().filter(|proof| !proof.mine) {
                game.open(proof.cell);
            }
            assert!(game.presses > before, "a guess is needed on board {number}: {view:?}");
        }
        assert_eq!(game.status, Status::Won);
    }
}

#[test]
fn the_same_number_and_press_lay_the_same_board() {
    let lay = || {
        let mut game = Game::new(Size::Large, Kind::NoGuess, 11, 0);
        game.lay(Cell { x: 4, y: 4 }, &GO);
        game.mines
    };
    assert_eq!(lay(), lay());
}

#[test]
fn a_laying_that_is_stopped_lays_nothing() {
    let mut game = Game::new(Size::Large, Kind::NoGuess, 1, 0);
    game.lay(Cell { x: 0, y: 0 }, &AtomicBool::new(true));
    assert!(!game.is_laid());
    assert_eq!(game.kind, Kind::NoGuess);
    assert!(game.tiles.iter().all(|&tile| tile == State::Closed));
}

#[test]
fn a_budget_that_ends_makes_an_any_board_and_says_so() {
    let mut game = Game::new(Size::Large, Kind::NoGuess, 1, 0);
    let mut random = Random::from_seed(1);
    game.lay_from(Cell { x: 0, y: 0 }, &mut random, &mut Budget::new(10, &GO));
    assert_eq!(game.seen().kind, Kind::Any);
    assert_eq!(game.mines.iter().filter(|&&mine| mine).count(), 99);
}

/// The time to lay a board, and how much of the budget the worst took.
#[test]
#[ignore = "a measurement, run by hand in release"]
fn times() {
    let sizes = [
        Size::Small,
        Size::Medium,
        Size::Large,
        Size::Custom { columns: 40, rows: 24, mines: 192 },
        Size::Custom { columns: 40, rows: 24, mines: 240 },
    ];
    for size in sizes {
        let grid = size.grid();
        let mut random = Random::from_seed(5);
        let mut times = Vec::new();
        let mut gave_up = 0;
        for number in 0..200 {
            let start = grid.cell(random.below(grid.len() as u32) as usize);
            let mut mines = Random::from_seed(number);
            let mut budget = Budget::new(lay::STEPS, &GO);
            let began = Instant::now();
            let laid = lay::without_a_guess(
                grid,
                size.mines(),
                grid.index(start),
                &mut mines,
                &mut budget,
            );
            times.push((began.elapsed().as_micros(), lay::STEPS - budget.left()));
            gave_up += u32::from(laid.is_none());
        }
        times.sort_unstable();
        let steps = times.iter().map(|time| time.1).max().unwrap_or(0);
        println!(
            "{size:?}: median {} us, 95th {} us, worst {} us, most steps {steps}, gave up {gave_up}",
            times[100].0, times[190].0, times[199].0
        );
    }
}
