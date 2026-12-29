// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! FreeCell's rules by example.

use super::{Cells, Choice, Pile, Refusal, Suit, carry, column, lay};

const FOUR: Choice = Choice::FreeCell { cells: Cells::Four };
const TWO: Choice = Choice::FreeCell { cells: Cells::Two };

#[test]
fn a_cell_holds_one_card_and_there_are_as_many_as_chosen() {
    let table = lay(TWO, &[(column(0), "5s 9d"), (Pile::Cell(0), "4c")]);
    assert_eq!(table.why_not(carry(column(0), Pile::Cell(0), 1)), Some(Refusal::CellTaken));
    assert_eq!(table.why_not(carry(column(0), Pile::Cell(1), 1)), None);
    assert_eq!(table.why_not(carry(column(0), Pile::Cell(2), 1)), Some(Refusal::NoSuchMove));
    assert_eq!(table.why_not(carry(column(0), column(1), 1)), None, "any card to an empty column");
}

#[test]
fn a_run_moves_as_far_as_the_cells_and_empty_columns_carry_it() {
    let full: Vec<(Pile, &str)> = (2..8).map(|n| (column(n), "Ks")).collect();
    let mut piles = vec![(column(0), "8h 7s 6d 5c"), (column(1), "8d"), (Pile::Cell(0), "2s")];
    piles.extend(full);
    let table = lay(FOUR, &piles);
    // Three free cells carry four cards, the three under the seven among them.
    assert_eq!(table.why_not(carry(column(0), column(1), 3)), None);
    let table = lay(TWO, &piles);
    assert_eq!(table.why_not(carry(column(0), column(1), 3)), Some(Refusal::TooMany { room: 2 }));

    // An empty column doubles the room, but not for a run that goes onto it.
    piles.truncate(3);
    piles.extend((2..7).map(|n| (column(n), "Ks")));
    let table = lay(TWO, &piles);
    assert_eq!(table.why_not(carry(column(0), column(1), 3)), None);
    assert_eq!(table.why_not(carry(column(0), column(7), 3)), Some(Refusal::TooMany { room: 2 }));
    assert_eq!(table.why_not(carry(column(0), column(7), 2)), None);
    assert_eq!(
        table.why_not(carry(column(0), Pile::Cell(1), 2)),
        Some(Refusal::TooMany { room: 1 })
    );
}

#[test]
fn a_foundation_takes_its_suit_and_gives_nothing_back() {
    let mut table = lay(FOUR, &[(column(0), "Kd As")]);
    let spades = Pile::of(Suit::Spades);
    assert_eq!(table.best_move(column(0), 1), Some(carry(column(0), spades, 1)));
    table.play(carry(column(0), spades, 1)).expect("the ace");
    assert_eq!(table.why_not(carry(spades, column(1), 1)), Some(Refusal::NoSuchMove));
    assert_eq!(table.seen().points, None);
}

#[test]
fn a_game_finishes_by_itself_once_the_foundations_can_take_it_all() {
    let mut table = lay(FOUR, &[(column(0), "2s Ah"), (column(1), "As"), (Pile::Cell(0), "2h")]);
    while let Some(mv) = table.finishing_move() {
        table.play(mv).expect("a finishing move");
    }
    assert!(table.won());
    let ordered = lay(FOUR, &[(column(0), "3s 2s As"), (column(1), "3h 2h Ah")]);
    assert!(ordered.finishing_move().is_some());
    let buried = lay(FOUR, &[(column(0), "As 2s"), (column(1), "Ks Qs")]);
    assert_eq!(buried.finishing_move(), None);
}
