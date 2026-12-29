// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! TriPeaks' and Pyramid's rules by example.

use super::{Choice, Event, Move, Passes, Pile, Refusal, Table, carry, column, lay};

const WRAP: Choice = Choice::TriPeaks { wrap: true };
const THREE: Choice = Choice::Pyramid { passes: Passes::Three };
const AWAY: Pile = Pile::Foundation(0);

fn pair(a: Pile, b: Pile) -> Move {
    Move::Pair { a, b }
}

#[test]
fn a_free_card_goes_on_one_above_or_below() {
    let mut table = lay(WRAP, &[(column(0), "7h"), (column(3), "8c"), (Pile::Waste, "Ks")]);
    table.fill(column(18), &super::cards("Ah"));
    table.fill(column(19), &super::cards("Qd"));
    assert_eq!(table.why_not(carry(column(0), Pile::Waste, 1)), Some(Refusal::Covered));
    assert_eq!(table.why_not(carry(column(3), Pile::Waste, 1)), Some(Refusal::NotAdjacent));
    assert_eq!(table.why_not(carry(column(19), Pile::Waste, 1)), None);
    assert_eq!(table.why_not(carry(column(18), Pile::Waste, 1)), None, "ace joins king");
    let mut strict = table;
    strict.choice = Choice::TriPeaks { wrap: false };
    assert_eq!(strict.why_not(carry(column(18), Pile::Waste, 1)), Some(Refusal::NotAdjacent));
}

#[test]
fn a_run_counts_up_until_the_stock_turns_and_each_peak_adds_more() {
    let mut table =
        lay(WRAP, &[(column(0), "7h"), (column(1), "6h"), (column(2), "5h"), (Pile::Waste, "8s")]);
    for place in [0, 1, 2] {
        table.play(carry(column(place), Pile::Waste, 1)).expect("one below");
    }
    assert!(table.won());
    assert_eq!(table.seen().points, Some(1 + 2 + 3 + 3 * 15 + 30));

    let mut table = lay(WRAP, &[(column(18), "7h"), (column(19), "3h"), (Pile::Waste, "8s")]);
    table.fill(Pile::Stock, &super::cards("2c"));
    table.play(carry(column(18), Pile::Waste, 1)).expect("one below");
    table.play(Move::Stock).expect("a turn");
    assert_eq!(table.seen().run, 0);
    table.play(carry(column(19), Pile::Waste, 1)).expect("one above");
    assert_eq!(table.seen().points, Some(2));
    assert_eq!(table.why_not(Move::Stock), Some(Refusal::Over));
}

#[test]
fn a_card_turns_when_both_cards_on_it_are_gone() {
    let mut table = lay(WRAP, &[(column(9), "2d"), (column(18), "7h"), (column(19), "6h")]);
    table.set_down(column(9), 1);
    table.fill(Pile::Waste, &super::cards("8s"));
    let first = table.play(carry(column(18), Pile::Waste, 1)).expect("one below");
    assert!(!first.iter().any(|e| matches!(e, Event::Turned { .. })));
    let second = table.play(carry(column(19), Pile::Waste, 1)).expect("one below");
    assert!(second.contains(&Event::Turned { pile: column(9), card: super::cards("2d")[0] }));
}

#[test]
fn every_place_of_a_new_deal_of_peaks_covers_as_drawn() {
    let table = Table::new(super::Deal { choice: WRAP, number: 5 });
    let seen = table.seen();
    for place in 0..28 {
        let pile = seen.pile(column(place)).expect("a place");
        assert_eq!(pile.covered, place < 18, "{place}");
        assert_eq!(pile.hidden, u8::from(place < 18), "{place}");
    }
}

#[test]
fn two_free_cards_of_thirteen_go_and_a_king_goes_alone() {
    let mut table = lay(
        THREE,
        &[
            (column(21), "6h"),
            (column(22), "7s"),
            (column(23), "Kd"),
            (column(24), "2c"),
            (column(15), "4c"),
        ],
    );
    table.fill(Pile::Waste, &super::cards("9d"));
    assert_eq!(table.why_not(pair(column(15), Pile::Waste)), Some(Refusal::NoSuchMove));
    assert_eq!(table.why_not(pair(Pile::Waste, column(15))), Some(Refusal::Covered));
    assert_eq!(table.why_not(pair(column(21), column(23))), Some(Refusal::NotThirteen));
    assert_eq!(table.why_not(carry(column(21), AWAY, 1)), Some(Refusal::NotThirteen));
    assert_eq!(table.drops(column(21), 1), [column(22)]);
    assert_eq!(table.best_move(column(23), 1), Some(carry(column(23), AWAY, 1)));
    table.play(pair(column(21), column(22))).expect("13");
    table.play(carry(column(23), AWAY, 1)).expect("a king");
    assert_eq!(table.seen().points, Some(10));
    assert_eq!(table.best_move(column(15), 1), Some(pair(Pile::Waste, column(15))));
}

#[test]
fn a_cleared_row_and_the_whole_pyramid_add_more() {
    let mut table = lay(THREE, &[(column(0), "Ks"), (column(1), "6s"), (column(2), "7s")]);
    let events = table.play(pair(column(1), column(2))).expect("13");
    assert!(events.contains(&Event::Row(1)));
    table.play(carry(column(0), AWAY, 1)).expect("the last king");
    assert!(table.won());
    assert_eq!(table.seen().points, Some(5 + 25 + 5 + 25 + 500));
}

#[test]
fn the_stock_comes_back_as_often_as_chosen() {
    for (passes, redeals) in [(Passes::One, 0), (Passes::Three, 2), (Passes::Unlimited, 7)] {
        let mut table = lay(Choice::Pyramid { passes }, &[(Pile::Stock, "2s"), (column(0), "Kd")]);
        for turn in 0..redeals {
            table.play(Move::Stock).expect("a turn");
            table.play(Move::Stock).unwrap_or_else(|e| panic!("redeal {turn}: {e:?}"));
        }
        table.play(Move::Stock).expect("the last turn");
        let left = table.seen().passes_left;
        match passes {
            Passes::Unlimited => assert_eq!(left, None),
            _ => {
                assert_eq!(left, Some(0));
                assert_eq!(table.why_not(Move::Stock), Some(Refusal::StockEmpty));
            }
        }
    }
}

#[test]
fn a_pyramid_with_any_number_of_passes_can_have_no_move_left() {
    let any = Choice::Pyramid { passes: Passes::Unlimited };
    let mut table = lay(any, &[(column(21), "2s"), (column(22), "3s")]);
    table.fill(Pile::Stock, &super::cards("4d 5d 6d 7h 8h 4c 5c"));
    assert!(table.stuck(), "the stock goes round for ever");
    table.fill(Pile::Waste, &super::cards("Jd"));
    assert!(!table.stuck(), "a two and a jack make 13");
}
