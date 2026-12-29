// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The three cases of "Why?", and on small boards every reason against every
//! way the mines could have lain.

use std::sync::atomic::AtomicBool;

use dukui::Random;

use super::{Cell, Game, Kind, Size, State, Status, at, rigged};
use crate::solver::{Budget, Rule, View, prove};

static GO: AtomicBool = AtomicBool::new(false);

#[test]
fn there_is_no_why_while_the_game_is_played() {
    let mut game = rigged(&["..*..", "..*..", "..*..", "..*..", "....."]);
    assert_eq!(game.why(&GO), None);
    game.open(at(0, 0));
    assert_eq!(game.why(&GO), None);
}

#[test]
fn a_mine_that_could_have_been_known_is_said_first() {
    let mut game = rigged(&["..*..", "..*..", "..*..", "..*..", "....."]);
    game.open(at(0, 0));
    game.open(at(2, 0));
    let why = game.why(&GO).expect("lost");
    assert_eq!(why.pressed, at(2, 0));
    let mine = why.mine.expect("the mine could have been known");
    assert!((1..=4).contains(&mine.steps.len()));
    assert!(mine.steps.iter().any(|step| step.mines.contains(&at(2, 0))));
    assert_eq!(why.likely.map(|(some, all)| some == all), Some(true));
    assert!(why.safe.is_some());
}

/// A number whose only closed tile is its mine, and one beside it with no
/// other, are told one after the other.
#[test]
fn a_reason_from_two_numbers_is_told_one_number_at_a_time() {
    let mut game = rigged(&["*..*.", ".....", ".....", "....*", "....."]);
    let grid = game.grid();
    for (tile, state) in game.tiles.iter_mut().enumerate() {
        if ![at(0, 0), at(2, 0), at(3, 0), at(4, 3)].contains(&grid.cell(tile)) {
            *state = State::Open;
        }
    }
    game.status = Status::Playing;
    game.open(at(4, 3));
    let safe = game.why(&GO).and_then(|why| why.safe).expect("a tile was safe");
    assert_eq!(safe.safe, [at(2, 0)]);
    assert_eq!(safe.rings.len(), 2);
    let [first, second] = &safe.steps[..] else { panic!("two steps: {:?}", safe.steps) };
    assert_eq!((first.rule, second.rule), (Rule::One, Rule::One));
    assert_eq!((first.mines.len(), second.safe.len()), (1, 1));
}

#[test]
fn a_press_with_nothing_to_know_is_bad_luck_with_its_chance() {
    // Two tiles of the corner, walled off: either may hold the third mine.
    let mut game = rigged(&["*.*..", "..*..", ".....", ".....", "....."]);
    let grid = game.grid();
    for (tile, state) in game.tiles.iter_mut().enumerate() {
        let cell = grid.cell(tile);
        if !matches!((cell.x, cell.y), (0, 0) | (1, 0) | (2, 0) | (2, 1)) {
            *state = State::Open;
        }
    }
    game.status = Status::Playing;
    game.open(at(0, 0));
    let why = game.why(&GO).expect("lost");
    assert_eq!((why.mine, why.safe), (None, None));
    assert_eq!(why.likely, Some((1, 2)));
}

#[test]
fn a_why_that_is_stopped_is_none() {
    let mut game = rigged(&["..*..", "..*..", "..*..", "..*..", "....."]);
    game.open(at(0, 0));
    game.open(at(2, 0));
    assert_eq!(game.why(&AtomicBool::new(true)), None);
}

/// The next set of as many bits, or none past the last.
fn next(set: u32) -> Option<u32> {
    let low = set.isolate_lowest_one();
    let up = set.checked_add(low)?;
    let next = up | (((up ^ set) >> 2) / low);
    (next < 1 << 25).then_some(next)
}

#[test]
fn every_reason_and_chance_is_that_of_every_way_the_mines_could_lie() {
    let games = if cfg!(debug_assertions) { 20 } else { 300 };
    let size = Size::Custom { columns: 5, rows: 5, mines: 6 };
    let mut random = Random::from_seed(9);
    let (mut lost, mut known, mut lucky) = (0, 0, 0);
    for number in 0.. {
        if lost == games {
            break;
        }
        let mut game = Game::new(size, Kind::Any, number, 0);
        let grid = game.grid();
        game.open(at(random.below(5) as u8, random.below(5) as u8));
        while game.status == Status::Playing {
            game.open(grid.cell(random.below(25) as usize));
        }
        if !matches!(game.status, Status::Lost(_)) {
            continue;
        }
        lost += 1;
        let open: Vec<(usize, u8)> = (0..25)
            .filter(|&tile| game.tiles[tile] == State::Open)
            .map(|tile| (tile, game.number_at(tile)))
            .collect();
        let around: Vec<u32> =
            (0..25).map(|tile| grid.around(tile).fold(0, |set, near| set | 1 << near)).collect();
        let shut: u32 = open.iter().fold(0, |set, &(tile, _)| set | 1 << tile);
        let mut all = 0u128;
        let mut with = [0u128; 25];
        let mut layout = Some(0b11_1111);
        while let Some(set) = layout {
            if set & shut == 0
                && open.iter().all(|&(tile, n)| (set & around[tile]).count_ones() == u32::from(n))
            {
                all += 1;
                for (tile, count) in with.iter_mut().enumerate() {
                    *count += u128::from(set >> tile & 1);
                }
            }
            layout = next(set);
        }
        let why = game.why(&GO).expect("lost");
        let pressed = grid.index(why.pressed);
        assert_eq!(why.likely, Some((with[pressed], all)), "game {number}");
        let is = |cell: &Cell, mine: bool| with[grid.index(*cell)] == if mine { all } else { 0 };
        assert_eq!(why.mine.is_some(), with[pressed] == all, "game {number}");
        let certain = (0..25).any(|tile| shut & (1 << tile) == 0 && with[tile] == 0);
        assert_eq!(why.safe.is_some(), certain, "game {number}");
        for reason in why.mine.iter().chain(&why.safe) {
            assert!((1..=4).contains(&reason.steps.len()), "game {number}: {reason:?}");
            for step in &reason.steps {
                assert!(step.mines.iter().all(|cell| is(cell, true)), "game {number}: {step:?}");
                assert!(step.safe.iter().all(|cell| is(cell, false)), "game {number}: {step:?}");
            }
        }
        known += u32::from(why.mine.is_some() || why.safe.is_some());
        lucky += u32::from(why.mine.is_none() && why.safe.is_none());
    }
    assert!(known > 0 && lucky > 0, "both kinds were tried: {known} and {lucky}");
}

/// The time "Why?" takes, after a loss at once and after one late in a game.
#[test]
#[ignore = "a measurement, run by hand in release"]
fn times() {
    for (size, kind) in [
        (Size::Large, Kind::Any),
        (Size::Large, Kind::NoGuess),
        (Size::Custom { columns: 40, rows: 24, mines: 192 }, Kind::Any),
    ] {
        for share in [0, 30, 60, 90] {
            let mut times = Vec::new();
            let mut uncounted = 0;
            for number in 0..100 {
                let mut game = Game::new(size, kind, number, 0);
                let grid = game.grid();
                game.open(at(15, 8));
                let mut random = Random::from_seed(number);
                let mut order: Vec<usize> = (0..grid.len()).collect();
                random.shuffle(&mut order);
                // Plays as a person would, from the open numbers, until this
                // much of the board is open or nothing is certain.
                while game.status == Status::Playing
                    && game.tiles.iter().filter(|&&t| t == State::Open).count()
                        < grid.len() * share / 100
                {
                    let view = View::from(&game.seen());
                    let proofs = prove(&view, &mut Budget::new(u64::MAX, &GO));
                    let presses = game.presses;
                    for proof in proofs.iter().filter(|proof| !proof.mine).take(3) {
                        game.open(proof.cell);
                    }
                    if game.presses == presses {
                        break;
                    }
                }
                if let Some(mine) = order
                    .iter()
                    .find(|&&tile| game.mines[tile] && game.tiles[tile] == State::Closed)
                {
                    game.open(grid.cell(*mine));
                }
                let began = std::time::Instant::now();
                if let Some(why) = game.why(&GO) {
                    times.push(began.elapsed().as_millis());
                    uncounted += u32::from(why.likely.is_none());
                }
            }
            times.sort_unstable();
            let n = times.len();
            if n == 0 {
                continue;
            }
            println!(
                "{size:?} {kind:?} {share}%: {n} losses, median {} ms, 95th {} ms, worst {} ms, \
                 {uncounted} with no chance counted",
                times[n / 2],
                times[n * 19 / 20],
                times[n - 1]
            );
        }
    }
}
