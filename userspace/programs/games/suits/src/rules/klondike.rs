// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Klondike: seven columns built down in turn red and black, four
//! foundations built up by suit, and a stock turned one or three at a time.

use super::table::{Sink, Table};
use super::{Card, Choice, Draw, Event, KING, Move, Pile, Refusal};

/// The columns.
pub(super) const COLUMNS: u8 = 7;

/// Whether `upper` may lie on `lower`, their ranks apart.
pub(crate) fn fits(lower: Card, upper: Card) -> bool {
    lower.suit.is_red() != upper.suit.is_red()
}

/// One card to the first column, two to the second and so on, a row at a
/// time, the last of each face up.
pub(super) fn deal(table: &mut Table) {
    for row in 0..COLUMNS {
        for column in row..COLUMNS {
            table.shift(Pile::Stock, Pile::Column(column), 1);
        }
    }
    for column in 0..COLUMNS {
        table.set_down(Pile::Column(column), column);
    }
}

pub(super) fn allows(table: &Table, mv: Move) -> Result<(), Refusal> {
    let (from, to, count) = match mv {
        Move::Carry { from, to, count } => (from, to, count),
        Move::Stock if table.len(Pile::Stock) + table.len(Pile::Waste) > 0 => return Ok(()),
        Move::Stock => return Err(Refusal::StockEmpty),
        Move::Pair { .. } => return Err(Refusal::NoSuchMove),
    };
    let source = match from {
        Pile::Column(n) => n < COLUMNS,
        Pile::Waste => count <= 1,
        Pile::Foundation(n) => n < 4 && count <= 1,
        _ => false,
    };
    if !source || from == to {
        return Err(Refusal::NoSuchMove);
    }
    let cards = table.held(from, count)?;
    if matches!(from, Pile::Column(_)) && count > table.run_of(from, fits) {
        return Err(Refusal::NotARun);
    }
    let first = cards[0];
    match to {
        Pile::Foundation(n) if n < 4 => {
            let next = count == 1 && Pile::of(first.suit) == to && first.rank == table.len(to) + 1;
            next.then_some(()).ok_or(Refusal::NotNextUp)
        }
        Pile::Column(n) if n < COLUMNS => match table.top(to) {
            None if first.rank == KING => Ok(()),
            None => Err(Refusal::OnlyKing),
            Some(top) if top.rank != first.rank + 1 => Err(Refusal::WrongRank),
            Some(top) if !fits(top, first) => Err(Refusal::WrongColor),
            Some(_) => Ok(()),
        },
        _ => Err(Refusal::NoSuchMove),
    }
}

pub(super) fn play(table: &mut Table, mv: Move, events: Sink<'_>) {
    let Choice::Klondike { draw, points, .. } = table.choice else { return };
    let (gain, loss) = match mv {
        Move::Stock if table.len(Pile::Stock) > 0 => {
            let count = table.len(Pile::Stock).min(if draw == Draw::One { 1 } else { 3 });
            for _ in 0..count {
                table.shift(Pile::Stock, Pile::Waste, 1);
            }
            let card = table.top(Pile::Waste);
            events(Event::Moved { from: Pile::Stock, to: Pile::Waste, count, card });
            (0, 0)
        }
        Move::Stock => {
            // One at a time, so that the first turned is the first again.
            for _ in 0..table.len(Pile::Waste) {
                table.shift(Pile::Waste, Pile::Stock, 1);
            }
            table.set_down(Pile::Stock, table.len(Pile::Stock));
            table.redeals = table.redeals.saturating_add(1);
            events(Event::Redealt);
            (0, if draw == Draw::One { 100 } else { 20 })
        }
        Move::Carry { from, to, count } => {
            table.carry(from, to, count, events);
            let turned = matches!(from, Pile::Column(_)) && table.turn_top(from, events);
            let carried = match (from, to) {
                (Pile::Foundation(_), _) => (0, 15),
                (_, Pile::Foundation(_)) => (10, 0),
                (Pile::Waste, _) => (5, 0),
                _ => (0, 0),
            };
            (carried.0 + if turned { 5 } else { 0 }, carried.1)
        }
        Move::Pair { .. } => return,
    };
    if points {
        table.points = (table.points + gain).saturating_sub(loss);
    }
}

/// A card to a foundation, else the stock turned.
pub(super) fn finishing(table: &Table) -> Option<Move> {
    table.foundation_move().or_else(|| allows(table, Move::Stock).ok().map(|()| Move::Stock))
}
