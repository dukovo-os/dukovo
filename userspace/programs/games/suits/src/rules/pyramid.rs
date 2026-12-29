// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pyramid: 28 cards open in seven rows. Two free cards that make 13 are
//! taken away, a king alone. A card is free when nothing covers it, and so
//! is the top turned card.

use super::table::{self, Sink, Table};
use super::{Choice, Event, KING, Move, Pile, Refusal};

/// The places of the pyramid.
pub(super) const PLACES: u8 = 28;
/// Its rows.
pub(super) const ROWS: u8 = 7;
/// The points for a pair or king, a row and the whole pyramid.
const TAKEN: u32 = 5;
const ROW: u32 = 25;
const CLEARED: u32 = 500;

/// The first place of `row`, from 0 at the top.
pub(super) fn first(row: u8) -> u8 {
    row * (row + 1) / 2
}

/// The row of `place`.
pub(super) fn row(place: u8) -> u8 {
    (1..ROWS).take_while(|&row| first(row) <= place).count() as u8
}

/// The two places that lie on `place`; none for the bottom row.
pub(crate) fn covers(place: u8) -> Option<[u8; 2]> {
    let row = row(place);
    (row + 1 < ROWS).then(|| {
        let left = first(row + 1) + place - first(row);
        [left, left + 1]
    })
}

/// Whether nothing lies on `place`.
pub(super) fn uncovered(table: &Table, place: u8) -> bool {
    covers(place).is_none_or(|two| two.iter().all(|&n| table.len(Pile::Column(n)) == 0))
}

pub(super) fn deal(table: &mut Table) {
    for place in 0..PLACES {
        table.shift(Pile::Stock, Pile::Column(place), 1);
    }
}

/// The rank of the free card of `pile`.
fn free(table: &Table, pile: Pile) -> Result<u8, Refusal> {
    match pile {
        Pile::Waste => {}
        Pile::Column(place) if place < PLACES => {
            if !uncovered(table, place) {
                return Err(Refusal::Covered);
            }
        }
        _ => return Err(Refusal::NoSuchMove),
    }
    table.top(pile).map(|card| card.rank).ok_or(Refusal::Empty)
}

pub(super) fn allows(table: &Table, mv: Move) -> Result<(), Refusal> {
    let Choice::Pyramid { passes } = table.choice else { return Err(Refusal::NoSuchMove) };
    match mv {
        Move::Stock => {
            let again =
                table.len(Pile::Waste) > 0 && table::passes_left(passes, table.redeals) != Some(0);
            (table.len(Pile::Stock) > 0 || again).then_some(()).ok_or(Refusal::StockEmpty)
        }
        Move::Carry { from, to: Pile::Foundation(0), count: 1 } => {
            let king = free(table, from)? == KING;
            king.then_some(()).ok_or(Refusal::NotThirteen)
        }
        Move::Pair { a, b } if a < b => {
            let sum = free(table, a)? + free(table, b)?;
            (sum == KING).then_some(()).ok_or(Refusal::NotThirteen)
        }
        _ => Err(Refusal::NoSuchMove),
    }
}

pub(super) fn play(table: &mut Table, mv: Move, events: Sink<'_>) {
    let away = Pile::Foundation(0);
    let taken = match mv {
        Move::Stock if table.len(Pile::Stock) > 0 => {
            table.carry(Pile::Stock, Pile::Waste, 1, events);
            return;
        }
        Move::Stock => {
            for _ in 0..table.len(Pile::Waste) {
                table.shift(Pile::Waste, Pile::Stock, 1);
            }
            table.set_down(Pile::Stock, table.len(Pile::Stock));
            table.redeals = table.redeals.saturating_add(1);
            events(Event::Redealt);
            return;
        }
        Move::Carry { from, .. } => [Some(from), None],
        Move::Pair { a, b } => [Some(a), Some(b)],
    };
    let empty = |table: &Table, row: u8| {
        (first(row)..first(row + 1)).all(|n| table.len(Pile::Column(n)) == 0)
    };
    let before: [bool; ROWS as usize] = std::array::from_fn(|row| empty(table, row as u8));
    for pile in taken.into_iter().flatten() {
        table.carry(pile, away, 1, events);
    }
    table.points += TAKEN;
    for row in 0..ROWS {
        if !before[usize::from(row)] && empty(table, row) {
            table.points += ROW;
            events(Event::Row(row));
        }
    }
    let taken_from_pyramid = taken.iter().flatten().any(|pile| matches!(pile, Pile::Column(_)));
    if taken_from_pyramid && (0..ROWS).all(|row| empty(table, row)) {
        table.points += CLEARED;
    }
}
