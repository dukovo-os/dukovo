// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! FreeCell: every card open in eight columns, and cells that hold a card
//! each. A run moves at once when the free cells and empty columns could
//! carry it a card at a time.

use super::klondike::fits;
use super::table::{Sink, Table};
use super::{Cells, Choice, Move, Pile, Refusal};

/// The columns.
pub(super) const COLUMNS: u8 = 8;

/// The number of free cells.
pub(super) fn cells(cells: Cells) -> u8 {
    match cells {
        Cells::Four => 4,
        Cells::Three => 3,
        Cells::Two => 2,
    }
}

pub(super) fn deal(table: &mut Table) {
    for card in 0..table.len(Pile::Stock) {
        table.shift(Pile::Stock, Pile::Column(card % COLUMNS), 1);
    }
}

/// The most cards that go onto `to`: a free cell carries one, and each empty
/// column beside the one aimed at doubles what the cells carry.
fn room(table: &Table, to: Pile) -> u8 {
    let Choice::FreeCell { cells: chosen } = table.choice else { return 0 };
    let free = (0..cells(chosen)).filter(|&n| table.len(Pile::Cell(n)) == 0).count() as u8;
    let empty =
        (0..COLUMNS).map(Pile::Column).filter(|&pile| pile != to && table.len(pile) == 0).count();
    (free + 1).saturating_mul(1 << empty.min(7))
}

pub(super) fn allows(table: &Table, mv: Move) -> Result<(), Refusal> {
    let Move::Carry { from, to, count } = mv else { return Err(Refusal::NoSuchMove) };
    let Choice::FreeCell { cells: chosen } = table.choice else { return Err(Refusal::NoSuchMove) };
    let has = |pile: Pile| match pile {
        Pile::Column(n) => n < COLUMNS,
        Pile::Cell(n) => n < cells(chosen),
        Pile::Foundation(n) => n < 4,
        Pile::Stock | Pile::Waste => false,
    };
    if !has(from) || !has(to) || from == to || matches!(from, Pile::Foundation(_)) {
        return Err(Refusal::NoSuchMove);
    }
    let first = table.held(from, count)?[0];
    if count > 1 && (!matches!(from, Pile::Column(_)) || count > table.run_of(from, fits)) {
        return Err(Refusal::NotARun);
    }
    match to {
        Pile::Foundation(_) => {
            let next = count == 1 && Pile::of(first.suit) == to && first.rank == table.len(to) + 1;
            next.then_some(()).ok_or(Refusal::NotNextUp)
        }
        Pile::Cell(_) if count > 1 => Err(Refusal::TooMany { room: 1 }),
        Pile::Cell(_) if table.len(to) > 0 => Err(Refusal::CellTaken),
        Pile::Cell(_) => Ok(()),
        _ => match table.top(to) {
            Some(top) if top.rank != first.rank + 1 => Err(Refusal::WrongRank),
            Some(top) if !fits(top, first) => Err(Refusal::WrongColor),
            _ => {
                let room = room(table, to);
                (count <= room).then_some(()).ok_or(Refusal::TooMany { room })
            }
        },
    }
}

pub(super) fn play(table: &mut Table, mv: Move, events: Sink<'_>) {
    if let Move::Carry { from, to, count } = mv {
        table.carry(from, to, count, events);
    }
}
