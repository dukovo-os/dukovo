// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Boards and results for the previews and the tests.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dukui::prelude::*;

use crate::kept::Results;
use crate::rules::seen::{Seen, Tile};
use crate::rules::{Cell, Game, Kind, Size, Status, Why};
use crate::solver::{Budget, View, prove};

/// Pictures by their number, from 0.
pub(super) const LIGHTHOUSE: u8 = 0;
pub(super) const KOI: u8 = 1;
const FOX: u8 = 2;
pub(super) const MOON_BAY: u8 = 3;
pub(super) const HERON: u8 = 4;

pub(super) fn december(day: u8) -> Date {
    Date::new(2026, 12, day).expect("the day is one there is")
}

/// What to say is found so that a board has `picture`.
fn all_but(picture: u8) -> u32 {
    !(1 << picture)
}

/// A board of `size` that is laid and has its first clearing.
pub(super) fn begun(size: Size, number: u64, picture: u8) -> Game {
    let mut game = Game::new(size, Kind::NoGuess, number, all_but(picture));
    let grid = game.grid();
    let first = Cell { x: grid.columns / 2, y: grid.rows / 2 };
    game.lay(first, &AtomicBool::new(false));
    game.open(first);
    game
}

fn is_closed(game: &Game, cell: Cell) -> bool {
    game.seen().tiles[game.grid().index(cell)] == Tile::Closed
}

/// Whether a press on `cell` sets off a mine.
pub(super) fn is_mine(game: &Game, cell: Cell) -> bool {
    let mut tried = game.clone();
    tried.open(cell);
    matches!(tried.status(), Status::Lost(_))
}

/// Whether an open number is beside `cell`.
fn is_reached(game: &Game, cell: Cell) -> bool {
    let (seen, grid) = (game.seen(), game.grid());
    grid.around(grid.index(cell)).any(|at| matches!(seen.tiles[at], Tile::Open(1..)))
}

/// Opens safe tiles and flags mines beside what is open, tile by tile, until
/// `share` of the board is open or it is won.
pub(super) fn go_on(game: &mut Game, share: f64) {
    let grid = game.grid();
    let enough = (share * grid.len() as f64) as usize;
    let open =
        |game: &Game| game.seen().tiles.iter().filter(|tile| matches!(tile, Tile::Open(_))).count();
    while matches!(game.status(), Status::Waiting | Status::Playing) && open(game) < enough {
        // The nearest to the middle first, as a clearing grows.
        let far = |cell: &Cell| {
            let off = |at: u8, of: u8| u32::from((2 * at).abs_diff(of)).pow(2);
            off(cell.x, grid.columns) + off(cell.y, grid.rows)
        };
        let next = (0..grid.len())
            .map(|at| grid.cell(at))
            .filter(|&cell| is_closed(game, cell) && is_reached(game, cell))
            .min_by_key(far);
        let Some(cell) = next else { return };
        if is_mine(game, cell) {
            game.flag(cell);
        } else {
            game.open(cell);
        }
    }
}

/// A board played until `share` of it is open, in `seconds`.
pub(super) fn played(size: Size, number: u64, picture: u8, share: f64, seconds: u32) -> Arc<Game> {
    let mut game = begun(size, number, picture);
    go_on(&mut game, share);
    game.add_time(seconds * 1000);
    Arc::new(game)
}

/// The board of the evening the designs show, cleared in 1:49, and its last
/// tile.
pub(super) fn today_won() -> (Arc<Game>, Cell) {
    let mut game = Game::today(december(25), all_but(LIGHTHOUSE));
    let grid = game.grid();
    let before = {
        let mut before = game.clone();
        while game.status() != Status::Won {
            before = game.clone();
            // The clock goes from the first press on.
            if game.seen().played_ms == 0 {
                game.add_time(109_000);
            }
            let open = game.seen().tiles.iter().filter(|it| matches!(it, Tile::Open(_))).count();
            go_on(&mut game, (open + 1) as f64 / grid.len() as f64);
        }
        before.seen()
    };
    let last = (0..grid.len())
        .rfind(|&at| {
            before.tiles[at] == Tile::Closed && matches!(game.seen().tiles[at], Tile::Open(_))
        })
        .map_or(Cell { x: 0, y: 0 }, |at| grid.cell(at));
    (Arc::new(game), last)
}

/// A Medium board lost where a safe tile could be known, and why.
pub(super) fn lost() -> (Arc<Game>, Why) {
    let is_told = |why: &Why| {
        why.mine.is_none()
            && why.safe.as_ref().is_some_and(|safe| safe.steps.len() == 2 && safe.safe.len() > 1)
    };
    find_loss(is_told)
}

/// A Small board lost by bad luck, and why.
pub(super) fn unlucky() -> (Arc<Game>, Why) {
    for number in 0..100 {
        let mut game = Game::new(Size::Small, Kind::Any, number, all_but(KOI));
        game.open(Cell { x: 4, y: 4 });
        game.add_time(44_000);
        open_all_known(&mut game);
        let grid = game.grid();
        let mines = (0..grid.len())
            .map(|at| grid.cell(at))
            .filter(|&cell| is_closed(&game, cell) && is_reached(&game, cell))
            .filter(|&cell| is_mine(&game, cell));
        for cell in mines {
            let mut game = game.clone();
            game.open(cell);
            let why = game.why(&AtomicBool::new(false));
            if let Some(why) = why.filter(|why| why.mine.is_none() && why.safe.is_none()) {
                return (Arc::new(game), why);
            }
        }
    }
    panic!("no board needs a guess");
}

/// Opens every tile that is certainly safe, until none is.
fn open_all_known(game: &mut Game) {
    let going = AtomicBool::new(false);
    while game.status() == Status::Playing {
        let proofs = prove(&View::from(&game.seen()), &mut Budget::new(u64::MAX, &going));
        let Some(safe) = proofs.iter().find(|proof| !proof.mine) else { return };
        game.open(safe.cell);
    }
}

/// The first Medium board that can be lost for a reason that `is_told`
/// takes.
fn find_loss(is_told: impl Fn(&Why) -> bool) -> (Arc<Game>, Why) {
    for number in 0..400 {
        let mut game = begun(Size::Medium, number, KOI);
        let grid = game.grid();
        game.add_time(58_000);
        for share in [0.35, 0.45, 0.55] {
            go_on(&mut game, share);
            if game.status() != Status::Playing {
                break;
            }
            let mines = (0..grid.len())
                .map(|at| grid.cell(at))
                .filter(|&cell| is_closed(&game, cell) && is_mine(&game, cell));
            for cell in mines {
                let mut game = game.clone();
                game.open(cell);
                if let Some(why) = game.why(&AtomicBool::new(false)).filter(|why| is_told(why)) {
                    return (Arc::new(game), why);
                }
            }
        }
    }
    panic!("no board is lost that way");
}

/// A Medium board as it is seen once it was won in `seconds`, or lost.
fn ended(won: bool, seconds: u64, picture: u8) -> Seen {
    let mut seen = Game::new(Size::Medium, Kind::NoGuess, 7, all_but(picture)).seen();
    seen.status = if won { Status::Won } else { Status::Lost(Cell { x: 0, y: 0 }) };
    seen.played_ms = seconds * 1000;
    seen
}

/// The results the designs show: 61 of 84 boards of a Medium size cleared,
/// five pictures found, and most days of the month.
pub(super) fn results() -> Results {
    let mut results = Results::default();
    for at in 0..81_u64 {
        let won = at * 7 % 81 >= 23;
        let picture = [LIGHTHOUSE, FOX, MOON_BAY, HERON][at as usize % 4];
        let day = december(1 + (at / 6) as u8);
        results.record(&ended(won, 150 + at * 37 % 200, picture), day);
    }
    for (day, seconds) in [(14, 112), (21, 118), (24, 121)] {
        results.record(&ended(true, seconds, KOI), december(day));
    }
    let days = [1, 2, 4, 5, 6, 7, 8, 11, 12, 13, 15, 16, 18, 19, 21, 22, 23, 24];
    for (at, day) in (0_u64..).zip(days) {
        let picture = [LIGHTHOUSE, KOI, MOON_BAY][at as usize % 3];
        let mut seen = ended(true, 125 + at * 29 % 90, picture);
        (seen.day, seen.went_on) = (Some(december(day)), true);
        results.record(&seen, december(day));
    }
    results
}
