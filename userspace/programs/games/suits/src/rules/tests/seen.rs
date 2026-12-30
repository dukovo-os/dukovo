// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person sees, and that nothing hidden comes with any answer: two
//! tables that differ only in cards that show no face answer alike.

use dukui::Random;

use super::games::{choice, simple};
use super::{Deal, Move, Pile, Table};

/// The games played, as many in a release build as the design asks for.
const GAMES: u64 = if cfg!(debug_assertions) { 26 } else { 1_000 };
const MOVES: usize = if cfg!(debug_assertions) { 25 } else { 80 };

/// Every answer a table gives of itself but the solver's and
/// [`Table::stuck`], which say only how a game can end.
fn assert_alike(one: &Table, other: &Table) {
    assert_eq!(one.seen(), other.seen());
    assert_eq!(one.moves(), other.moves());
    assert_eq!(one.finishing_move(), other.finishing_move());
    assert_eq!(one.won(), other.won());
    let piles = one.piles();
    assert_eq!(piles, other.piles());
    for &from in &piles {
        for count in 0..=14 {
            assert_eq!(one.drops(from, count), other.drops(from, count));
            assert_eq!(one.best_move(from, count), other.best_move(from, count));
            for &to in &piles {
                let mv = Move::Carry { from, to, count };
                assert_eq!(one.why_not(mv), other.why_not(mv), "{mv:?}");
            }
        }
        for &to in &piles {
            let mv = Move::Pair { a: from, b: to };
            assert_eq!(one.why_not(mv), other.why_not(mv), "{mv:?}");
        }
    }
    assert_eq!(one.why_not(Move::Stock), other.why_not(Move::Stock));
}

#[test]
fn two_worlds_that_differ_in_what_is_hidden_answer_alike() {
    let mut differed = 0;
    for number in 0..GAMES {
        let mut table = Table::new(Deal { choice: choice(number), number: number + 500 });
        let mut random = Random::from_seed(number);
        for _ in 0..MOVES {
            let mut other = table;
            other.shuffle_hidden(&mut random);
            differed += u32::from(other != table);
            assert_alike(&table, &other);
            let Some(mv) = simple(&table, &mut random) else { break };
            table.play(mv).expect("a move");
        }
    }
    assert!(u64::from(differed) > GAMES, "{differed}");
}

#[test]
fn a_card_turned_up_alone_is_seen() {
    let table = Table::new(Deal { choice: choice(0), number: 1 });
    let seen = table.seen();
    let last = seen.pile(Pile::Column(6)).expect("a column");
    assert_eq!((last.hidden, last.cards.len()), (6, 1));
    assert_eq!(
        seen.pile(Pile::Stock).map(|stock| (stock.hidden, stock.cards.len())),
        Some((24, 0))
    );
}
