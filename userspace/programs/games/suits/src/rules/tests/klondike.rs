// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Klondike's rules by example.

use super::{Choice, Draw, Event, Move, Pile, Refusal, Suit, cards, carry, column, lay};

const ONE: Choice = Choice::Klondike { draw: Draw::One, winnable: true, points: true };
const THREE: Choice = Choice::Klondike { draw: Draw::Three, winnable: true, points: true };

#[test]
fn columns_go_down_in_turn_red_and_black_and_take_a_king_when_empty() {
    let table = lay(ONE, &[(column(0), "8s"), (column(1), "7h"), (column(2), "7c Kd")]);
    assert_eq!(table.why_not(carry(column(1), column(0), 1)), None);
    assert_eq!(table.why_not(carry(column(0), column(1), 1)), Some(Refusal::WrongRank));
    let mut clubs = table;
    clubs.shift(column(2), column(3), 1);
    assert_eq!(clubs.why_not(carry(column(2), column(0), 1)), Some(Refusal::WrongColor));
    assert_eq!(table.why_not(carry(column(1), column(3), 1)), Some(Refusal::OnlyKing));
    assert_eq!(table.why_not(carry(column(2), column(3), 1)), None);
    assert_eq!(table.why_not(carry(column(2), column(3), 2)), Some(Refusal::NotARun));
}

#[test]
fn foundations_go_up_by_suit_and_give_a_card_back() {
    let mut table = lay(ONE, &[(column(0), "3c 2h"), (column(1), "Ah"), (column(2), "3s")]);
    let hearts = Pile::of(Suit::Hearts);
    assert_eq!(table.why_not(carry(column(0), hearts, 1)), Some(Refusal::NotNextUp));
    assert_eq!(
        table.why_not(carry(column(1), Pile::of(Suit::Spades), 1)),
        Some(Refusal::NotNextUp)
    );
    table.play(carry(column(1), hearts, 1)).expect("the ace");
    table.play(carry(column(0), hearts, 1)).expect("the two");
    assert_eq!(table.seen().points, Some(20));
    table.play(carry(hearts, column(2), 1)).expect("back onto the three");
    assert_eq!(table.seen().points, Some(5));
    assert_eq!(table.top(column(2)).map(|card| card.rank), Some(2));
}

#[test]
fn a_card_uncovered_turns_and_brings_five_points() {
    let mut table = lay(ONE, &[(column(0), "9d Kh")]);
    table.set_down(column(0), 1);
    let events = table.play(carry(column(0), column(1), 1)).expect("a king");
    assert_eq!(events[1], Event::Turned { pile: column(0), card: cards("9d")[0] });
    assert_eq!(table.seen().points, Some(5));
}

#[test]
fn the_stock_turns_one_or_three_and_comes_round_at_a_price() {
    for (choice, turned, price) in [(ONE, 1, 100), (THREE, 3, 20)] {
        let mut table = lay(choice, &[(Pile::Stock, "2s 3s 4s 5s Ah"), (column(0), "Kd")]);
        table.points = 150;
        table.play(Move::Stock).expect("a turn");
        assert_eq!(table.len(Pile::Waste), turned);
        assert_eq!(table.top(Pile::Waste).map(|c| c.rank), Some(if turned == 1 { 1 } else { 4 }));
        while table.len(Pile::Stock) > 0 {
            table.play(Move::Stock).expect("a turn");
        }
        assert_eq!(table.play(Move::Stock).expect("a redeal"), [Event::Redealt]);
        assert_eq!(table.seen().points, Some(150 - price));
        table.play(Move::Stock).expect("a turn");
        assert_eq!(table.top(Pile::Waste).map(|c| c.rank), Some(if turned == 1 { 1 } else { 4 }));
    }
    let bare = lay(ONE, &[(column(0), "Kd")]);
    assert_eq!(bare.why_not(Move::Stock), Some(Refusal::StockEmpty));
}

#[test]
fn points_never_go_below_nothing_and_are_left_out_when_not_wanted() {
    let mut table = lay(ONE, &[(Pile::Waste, "5s"), (column(0), "Kd")]);
    table.play(Move::Stock).expect("a redeal");
    assert_eq!(table.seen().points, Some(0));
    let none = Choice::Klondike { draw: Draw::One, winnable: false, points: false };
    let mut table = lay(none, &[(column(0), "Ah"), (column(1), "Kd")]);
    table.play(carry(column(0), Pile::of(Suit::Hearts), 1)).expect("the ace");
    assert_eq!(table.seen().points, None);
}

#[test]
fn a_click_goes_to_the_foundation_then_the_longest_run_then_a_free_column() {
    let table = lay(ONE, &[(column(0), "8s"), (column(1), "9h 8c"), (column(2), "7d")]);
    // Both black eights take the seven; the longer run wins.
    assert_eq!(table.best_move(column(2), 1), Some(carry(column(2), column(1), 1)));
    let table = lay(ONE, &[(column(0), "3c Ah"), (column(1), "2s")]);
    let hearts = Pile::of(Suit::Hearts);
    assert_eq!(table.best_move(column(0), 1), Some(carry(column(0), hearts, 1)));
    let table = lay(ONE, &[(column(0), "3c Ks"), (column(1), "Kd")]);
    assert_eq!(table.best_move(column(0), 1), Some(carry(column(0), column(2), 1)));
    assert_eq!(table.best_move(column(1), 1), None, "a king has nowhere better");
}

#[test]
fn a_table_with_every_card_up_finishes_one_move_at_a_time() {
    let mut table = lay(ONE, &[(column(0), "2s"), (column(1), "2h"), (Pile::Stock, "Ah As")]);
    let mut moves = 0;
    while let Some(mv) = table.finishing_move() {
        table.play(mv).expect("a finishing move");
        moves += 1;
    }
    assert!(table.won());
    assert_eq!(moves, 6, "two turns and four cards");
    let mut hidden = lay(ONE, &[(column(0), "2s As")]);
    hidden.set_down(column(0), 1);
    assert_eq!(hidden.finishing_move(), None);
    let three = lay(THREE, &[(Pile::Stock, "As 2s"), (column(0), "Ks")]);
    assert_eq!(three.finishing_move(), None, "the order of turned cards would tell");
}

#[test]
fn a_table_is_stuck_when_only_idle_moves_are_left() {
    // Nothing goes anywhere, however often the stock turns.
    let stuck = lay(ONE, &[(column(0), "Ks"), (column(1), "9h"), (Pile::Stock, "5s 7d")]);
    assert!(stuck.stuck());
    let free = lay(ONE, &[(column(0), "Ks"), (column(1), "9h"), (Pile::Stock, "8s 7d")]);
    assert!(!free.stuck(), "a card further down the stock can be played");
}

#[test]
fn a_card_that_only_goes_to_and_fro_is_no_move_left() {
    // The red seven lies as well on one black eight as on the other.
    let to_and_fro = lay(ONE, &[(column(0), "Kc 8s 7h"), (column(1), "Ks 8c")]);
    let mut to_and_fro = to_and_fro;
    to_and_fro.fill(Pile::Stock, &cards("4s 5s"));
    assert!(to_and_fro.stuck());
    // Off the eight of spades, the seven of spades is home and the eight can follow.
    let mut frees = lay(ONE, &[(column(0), "Kc 8s 7h"), (column(1), "Ks 8c")]);
    frees.fill(Pile::of(Suit::Spades), &cards("As 2s 3s 4s 5s 6s 7s"));
    assert!(!frees.stuck());
}
