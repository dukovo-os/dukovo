// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Games and results for the previews and the tests.

use std::sync::atomic::AtomicBool;

use dukui::prelude::*;

use crate::kept::{Day, Game, Helped, Last, Results, Streak, Tally};
use crate::rules::{
    Cells, Choice, Deal, Draw, Kind, Move, Passes, Pile, SeenPile, SpiderSuits, Table,
};
use crate::solver::{self, Answer};

pub(super) const KLONDIKE: Choice =
    Choice::Klondike { draw: Draw::One, winnable: true, points: true };
pub(super) const SPIDER: Choice = Choice::Spider { suits: SpiderSuits::Two };
pub(super) const FREE_CELL: Choice = Choice::FreeCell { cells: Cells::Four };
pub(super) const TRI_PEAKS: Choice = Choice::TriPeaks { wrap: true };
pub(super) const PYRAMID: Choice = Choice::Pyramid { passes: Passes::Three };

pub(super) fn december(day: u8) -> Date {
    Date::new(2026, 12, day).expect("the day is one there is")
}

/// The results of some weeks.
pub(super) fn results() -> Results {
    let tally = |choice, played, won, fastest_seconds: Option<u64>, fewest| Tally {
        choice,
        played,
        won,
        fastest_ms: fastest_seconds.map(|seconds| seconds * 1000),
        fewest,
    };
    let three = |winnable| Choice::Klondike { draw: Draw::Three, winnable, points: true };
    let streak = |kind, now, best| Streak { kind, now, best };
    let games = |kind, won: &str| {
        won.chars().rev().map(move |game| Last { kind, won: game == 'W' }).collect::<Vec<_>>()
    };
    let days = [1, 2, 4, 5, 6, 7, 8, 11, 12, 13, 15, 16, 18, 19, 20, 21, 23, 24];
    Results {
        tallies: vec![
            tally(KLONDIKE, 21, 14, Some(188), Some(96)),
            tally(three(true), 18, 9, Some(271), Some(118)),
            tally(three(false), 2, 0, None, None),
            tally(SPIDER, 19, 6, Some(655), Some(142)),
            tally(FREE_CELL, 33, 31, Some(201), Some(84)),
            tally(TRI_PEAKS, 20, 12, Some(95), Some(41)),
            tally(PYRAMID, 26, 4, Some(143), Some(52)),
        ],
        streaks: vec![
            streak(Kind::Klondike, 3, 7),
            streak(Kind::Spider, 0, 2),
            streak(Kind::FreeCell, 12, 15),
            streak(Kind::TriPeaks, 1, 4),
            streak(Kind::Pyramid, 0, 1),
        ],
        last: [
            games(Kind::Klondike, "W.WW.WWW..WWWW.W.WWW"),
            games(Kind::FreeCell, "WWWWW.WWWWWW"),
        ]
        .concat(),
        days: days.map(|day| Day { day: december(day), won: true }).to_vec(),
        deals_won: vec![1, 617],
        helped: vec![Helped { kind: Kind::Klondike, games: 3 }],
    }
}

/// The deal of `choice` with this number, after so many moves of a way to
/// win it, which there has to be.
pub(super) fn played(choice: Choice, number: u64, moves: usize) -> Game {
    let mut game = Game::new(Deal { choice, number }, None).expect("the deal is one there is");
    let table = *game.history.table();
    let Answer::Won(way) = solver::solve(&table, 5_000, &AtomicBool::new(false)) else {
        panic!("deal {number} of {choice:?} has a way to win that is found");
    };
    for mv in way.into_iter().take(moves) {
        game.history.play(mv).expect("the way is made of moves that are allowed");
    }
    game.played_ms = 4_330 * game.history.at() as u64;
    game
}

/// The same deal played without looking ahead, for so many moves or until
/// none is left.
pub(super) fn careless(choice: Choice, number: u64, moves: usize) -> Game {
    let mut game = Game::new(Deal { choice, number }, None).expect("the deal is one there is");
    while game.history.at() < moves {
        let table = *game.history.table();
        // Once through the stock with nothing else to do is the end of it.
        let last = game.history.moves().iter().rev();
        let turned = last.take_while(|mv| **mv == Move::Stock).count();
        let Some(mv) = first_that_helps(&table).filter(|_| turned < 26) else { break };
        game.history.play(mv).expect("the move is one of those allowed");
    }
    game.played_ms = 5_100 * game.history.at() as u64;
    game
}

/// The best move of the first pile whose cards go somewhere with some use.
fn first_that_helps(table: &Table) -> Option<Move> {
    let seen = table.seen();
    let best = |lies: &SeenPile| {
        let mv = table.best_move(lies.pile, lies.cards.len() as u8)?;
        let Move::Carry { from, count, .. } = mv else { return Some(mv) };
        // A whole pile that goes to another only leaves a hole.
        let whole = usize::from(count) == lies.cards.len() && lies.hidden == 0;
        (!(whole && matches!(from, Pile::Column(_)))).then_some(mv)
    };
    let piles = seen.piles.iter().filter(|lies| {
        matches!(lies.pile, Pile::Column(_) | Pile::Waste) && !lies.cards.is_empty()
    });
    let turn = || table.moves().into_iter().find(|mv| *mv == Move::Stock);
    piles.filter_map(best).next().or_else(turn)
}
