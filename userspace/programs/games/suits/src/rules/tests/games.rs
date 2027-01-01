// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Thousands of seeded games by a simple player, with the rules' promises
//! checked after every move. Each is kept with serde half way and goes on
//! from what was kept.

use dukui::Random;

use super::{Choice, Deal, Move, Pile, Table, number_of_cards, whole};
use crate::rules::{Cells, Draw, History, Passes, SpiderSuits};

/// The games played: all of them in a release build, and in a debug build,
/// which is many times slower, a few of every choice.
const GAMES: u64 = if cfg!(debug_assertions) { 36 } else { 10_000 };
/// The moves a game is followed for.
const MOVES: usize = if cfg!(debug_assertions) { 60 } else { 150 };

/// The choices of game `number`, over all of them.
pub(super) fn choice(number: u64) -> Choice {
    let klondike = |draw| Choice::Klondike { draw, winnable: false, points: true };
    let choices = [
        klondike(Draw::One),
        klondike(Draw::Three),
        Choice::Spider { suits: SpiderSuits::One },
        Choice::Spider { suits: SpiderSuits::Two },
        Choice::Spider { suits: SpiderSuits::Four },
        Choice::FreeCell { cells: Cells::Four },
        Choice::FreeCell { cells: Cells::Three },
        Choice::FreeCell { cells: Cells::Two },
        Choice::TriPeaks { wrap: true },
        Choice::TriPeaks { wrap: false },
        Choice::Pyramid { passes: Passes::One },
        Choice::Pyramid { passes: Passes::Three },
        Choice::Pyramid { passes: Passes::Unlimited },
    ];
    choices[(number % choices.len() as u64) as usize]
}

/// The move of a player who finishes a finished game, else sends the first
/// card that has a best place there, else turns the stock, and now and then
/// plays any move at all.
pub(super) fn simple(table: &Table, random: &mut Random) -> Option<Move> {
    if random.below(5) > 0 {
        if let Some(mv) = table.finishing_move() {
            return Some(mv);
        }
        let mut best = table
            .piles()
            .into_iter()
            .flat_map(|pile| (1..=table.len(pile) - table.down(pile)).map(move |n| (pile, n)))
            .filter_map(|(pile, count)| table.best_move(pile, count));
        if let Some(mv) = best.find(
            |mv| !matches!(mv, Move::Carry { from, .. } if matches!(from, Pile::Foundation(_))),
        ) {
            return Some(mv);
        }
        if table.why_not(Move::Stock).is_none() {
            return Some(Move::Stock);
        }
    }
    random.pick(&table.moves()).copied()
}

/// What must hold after every move.
fn check(table: &Table) {
    let cards = number_of_cards(table.choice().kind());
    whole(table, cards);
    let seen = table.seen();
    let counted: usize =
        seen.piles.iter().map(|pile| usize::from(pile.hidden) + pile.cards.len()).sum();
    assert_eq!(counted, cards);
    for pile in &seen.piles {
        assert_eq!(usize::from(pile.hidden) + pile.cards.len(), usize::from(table.len(pile.pile)));
        assert!(!table.won() || pile.hidden == 0, "all is seen after a game");
    }
}

#[test]
fn thousands_of_games_keep_every_card_and_go_on_alike_when_kept() {
    let mut won = 0;
    for number in 0..GAMES {
        let deal = Deal { choice: choice(number), number: number + 1 };
        let mut history = History::new(deal).expect("a deal");
        let mut random = Random::from_seed(number);
        let mut kept: Option<History> = None;
        for turn in 0..MOVES {
            if turn == MOVES / 3 {
                let text = serde_json::to_string(&history).expect("text");
                kept = Some(serde_json::from_str(&text).expect("a game"));
            }
            let Some(mv) = simple(history.table(), &mut random) else { break };
            let events = history.play(mv).unwrap_or_else(|why| panic!("{deal:?}: {mv:?} {why:?}"));
            if let Some(kept) = &mut kept {
                assert_eq!(kept.play(mv), Ok(events), "{deal:?}");
            }
            check(history.table());
            if history.table().won() {
                won += 1;
                break;
            }
        }
        if let Some(kept) = kept {
            assert_eq!(kept, history, "{deal:?}");
        }
    }
    eprintln!("{won} of {GAMES} games won by the simple player");
    assert!(won > 0);
}
