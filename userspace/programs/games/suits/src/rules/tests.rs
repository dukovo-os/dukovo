// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The design's rules, each by example, on tables laid out by hand.

use std::collections::HashSet;

use dukui::Random;
use dukui::time::Date;

use super::{
    Card, Cells, Choice, Deal, Draw, Event, FREECELL_DEALS, KINDS, Kind, Move, Passes, Pile,
    Refusal, SpiderSuits, Suit, Table,
};

mod freecell;
mod games;
mod history;
mod klondike;
mod peaks;
mod seen;
mod spider;

/// The cards a text names, such as "As 10h Kd".
pub(crate) fn cards(text: &str) -> Vec<Card> {
    text.split_whitespace()
        .map(|name| {
            let (rank, suit) = name.split_at(name.len() - 1);
            let rank = match rank {
                "A" => 1,
                "J" => 11,
                "Q" => 12,
                "K" => 13,
                number => number.parse().expect("a rank"),
            };
            let suit = match suit {
                "s" => Suit::Spades,
                "h" => Suit::Hearts,
                "d" => Suit::Diamonds,
                "c" => Suit::Clubs,
                other => panic!("{other}"),
            };
            Card { suit, rank, copy: 0 }
        })
        .collect()
}

/// A table of `choice` with these piles, their cards face up.
pub(crate) fn lay(choice: Choice, piles: &[(Pile, &str)]) -> Table {
    let mut table = Table::empty(choice);
    for &(pile, text) in piles {
        table.fill(pile, &cards(text));
    }
    table
}

pub(super) fn carry(from: Pile, to: Pile, count: u8) -> Move {
    Move::Carry { from, to, count }
}

pub(super) fn column(n: u8) -> Pile {
    Pile::Column(n)
}

/// Every card of the deal is on the table, once.
pub(crate) fn whole(table: &Table, cards: usize) {
    let all: Vec<Card> = table.piles().iter().flat_map(|&pile| table.pile(pile).to_vec()).collect();
    let kinds: HashSet<Card> = all.iter().copied().collect();
    assert_eq!((all.len(), kinds.len()), (cards, cards), "a card was lost or doubled");
}

pub(crate) fn number_of_cards(kind: Kind) -> usize {
    if kind == Kind::Spider { 104 } else { 52 }
}

#[test]
fn a_deal_lays_out_each_solitaire() {
    let lengths = |kind| {
        let table = Table::new(Deal { choice: Choice::first(kind), number: 3 });
        whole(&table, number_of_cards(kind));
        let columns: Vec<u8> =
            (0..10).map(|n| table.len(column(n))).filter(|&len| len > 0).collect();
        (columns, table.len(Pile::Stock), table.len(Pile::Waste))
    };
    assert_eq!(lengths(Kind::Klondike), (vec![1, 2, 3, 4, 5, 6, 7], 24, 0));
    assert_eq!(lengths(Kind::Spider), (vec![6, 6, 6, 6, 5, 5, 5, 5, 5, 5], 50, 0));
    assert_eq!(lengths(Kind::FreeCell), (vec![7, 7, 7, 7, 6, 6, 6, 6], 0, 0));
    assert_eq!(lengths(Kind::TriPeaks), (vec![1; 10], 23, 1));
    assert_eq!(lengths(Kind::Pyramid), (vec![1; 10], 24, 0));
}

#[test]
fn freecells_first_deal_is_the_same_everywhere_and_always() {
    let table = Table::new(Deal { choice: Choice::first(Kind::FreeCell), number: 1 });
    let top: Vec<Card> = (0..8).filter_map(|n| table.top(column(n))).collect();
    assert_eq!(top, cards("10c 9d Kh 10s Kc 5d 6d 8h"));
    assert!(Deal { choice: table.choice(), number: FREECELL_DEALS }.is_sound());
    for number in [0, FREECELL_DEALS + 1] {
        assert!(!Deal { choice: table.choice(), number }.is_sound());
    }
}

#[test]
fn the_solitaire_of_the_day_goes_round_by_the_day_of_the_year() {
    let first = Date::new(2027, 1, 1).expect("a day");
    for days in 0..12 {
        assert_eq!(Kind::of_day(first.plus_days(days)), KINDS[(days as usize + 4) % 5]);
    }
    assert_eq!(Kind::of_day(Date::new(2026, 12, 26).expect("a day")), KINDS[(359 + 4) % 5]);
}

#[test]
fn a_move_is_kept_as_three_numbers() {
    let moves = [
        Move::Stock,
        carry(Pile::Waste, column(27), 1),
        Move::Pair { a: Pile::Waste, b: column(0) },
    ];
    let text = serde_json::to_string(&moves).expect("text");
    assert_eq!(text, "[[0,0,0],[1,41,1],[1,14,0]]");
    assert_eq!(serde_json::from_str::<Vec<Move>>(&text).expect("moves"), moves);
    assert!(serde_json::from_str::<Move>("[42,1,1]").is_err());
}

/// Random play in every solitaire and choice keeps every card, plays every
/// listed move and no other, and shows the same to two tables alike.
#[test]
fn random_moves_neither_lose_nor_double_a_card() {
    let choices = [
        Choice::Klondike { draw: Draw::One, winnable: false, points: true },
        Choice::Klondike { draw: Draw::Three, winnable: false, points: false },
        Choice::Spider { suits: SpiderSuits::One },
        Choice::Spider { suits: SpiderSuits::Four },
        Choice::FreeCell { cells: Cells::Two },
        Choice::FreeCell { cells: Cells::Four },
        Choice::TriPeaks { wrap: false },
        Choice::Pyramid { passes: Passes::One },
        Choice::Pyramid { passes: Passes::Unlimited },
    ];
    let mut random = Random::from_seed(11);
    for (number, &choice) in choices.iter().enumerate() {
        let mut table = Table::new(Deal { choice, number: number as u64 + 1 });
        for _ in 0..150 {
            let moves = table.moves();
            assert!(moves.iter().all(|&mv| table.why_not(mv).is_none()));
            for &pile in &table.piles() {
                for count in 1..=table.len(pile) {
                    if let Some(mv) = table.best_move(pile, count) {
                        assert!(moves.contains(&mv), "{mv:?} is no move of {choice:?}");
                    }
                }
            }
            let Some(&mv) = random.pick(&moves) else { break };
            let events = table.play(mv).expect("a listed move");
            assert_eq!(events.contains(&Event::Won), table.won());
            whole(&table, number_of_cards(choice.kind()));
        }
    }
}

#[test]
fn a_refused_move_leaves_the_table() {
    let mut table = Table::new(Deal { choice: Choice::first(Kind::Klondike), number: 1 });
    let before = table;
    assert_eq!(table.play(carry(column(6), column(0), 2)), Err(Refusal::FaceDown));
    assert_eq!(table.play(carry(column(6), column(0), 8)), Err(Refusal::Empty));
    assert_eq!(table.play(carry(Pile::Cell(0), column(0), 1)), Err(Refusal::NoSuchMove));
    assert_eq!(table.play(Move::Pair { a: column(0), b: column(1) }), Err(Refusal::NoSuchMove));
    assert_eq!(table, before);
}
