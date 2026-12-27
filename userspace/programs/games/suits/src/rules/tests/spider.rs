// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Spider's rules by example.

use super::{Choice, Event, Move, Pile, Refusal, SpiderSuits, Suit, carry, column, lay};

const CHOICE: Choice = Choice::Spider { suits: SpiderSuits::Four };

#[test]
fn a_card_lies_on_any_suit_but_a_run_moves_in_one() {
    let table = lay(CHOICE, &[(column(0), "9s 8h 7h"), (column(1), "9d"), (column(2), "8c")]);
    assert_eq!(table.why_not(carry(column(0), column(1), 2)), None);
    assert_eq!(table.why_not(carry(column(0), column(3), 3)), Some(Refusal::NotARun));
    assert_eq!(table.why_not(carry(column(0), column(2), 1)), None);
    assert_eq!(table.why_not(carry(column(2), column(1), 1)), None);
    assert_eq!(table.why_not(carry(column(1), column(2), 1)), Some(Refusal::WrongRank));
}

#[test]
fn a_row_is_dealt_only_when_every_column_has_a_card() {
    let mut piles: Vec<_> = (0..9).map(|n| (column(n), "9s")).collect();
    piles.push((Pile::Stock, "2s 3s"));
    let mut table = lay(CHOICE, &piles);
    assert_eq!(table.why_not(Move::Stock), Some(Refusal::EmptyColumn));
    table.fill(column(9), &super::cards("5h"));
    let events = table.play(Move::Stock).expect("a row, as far as the cards go");
    assert_eq!(events.len(), 2);
    assert_eq!(table.len(column(0)), 2);
    assert_eq!(table.why_not(Move::Stock), Some(Refusal::StockEmpty));
}

#[test]
fn a_run_from_king_to_ace_goes_and_the_card_under_it_turns() {
    let run = "3d Ks Qs Js 10s 9s 8s 7s 6s 5s 4s 3s 2s";
    let mut table = lay(CHOICE, &[(column(0), run), (column(1), "As"), (column(2), "5h")]);
    table.set_down(column(0), 1);
    let events = table.play(carry(column(1), column(0), 1)).expect("the ace");
    let to = Pile::Foundation(0);
    assert_eq!(events[1], Event::Run { suit: Suit::Spades, from: column(0), to });
    assert_eq!(events[2], Event::Turned { pile: column(0), card: super::cards("3d")[0] });
    assert_eq!((table.len(to), table.len(column(0))), (13, 1));
    assert_eq!(table.seen().runs, 1);
}

#[test]
fn a_click_keeps_a_suit_together_over_any_longer_column() {
    let table = lay(CHOICE, &[(column(0), "8h"), (column(1), "9s 8s"), (column(2), "7s")]);
    assert_eq!(table.best_move(column(2), 1), Some(carry(column(2), column(1), 1)));
    let table = lay(CHOICE, &[(column(0), "9s 8h"), (column(1), "8s"), (column(2), "7s")]);
    assert_eq!(table.best_move(column(2), 1), Some(carry(column(2), column(1), 1)));
}

#[test]
fn a_table_all_open_finishes_by_joining_the_suits() {
    let mut table =
        lay(CHOICE, &[(column(0), "Ks Qs Js 10s 9s 8s 7s"), (column(1), "6s 5s 4s 3s 2s As")]);
    let join = table.finishing_move().expect("a join");
    assert_eq!(join, carry(column(1), column(0), 6));
    table.play(join).expect("a move");
    assert!(table.won());
}
