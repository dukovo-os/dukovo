// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Spider: 104 cards in ten columns. A card lies on any card one above it,
//! a run of one suit moves together, and one from king to ace goes to a
//! foundation.

use super::table::{Sink, Table};
use super::{ACE, Card, Event, KING, Move, Pile, Refusal, SUITS, SpiderSuits, Suit};

/// The columns.
pub(super) const COLUMNS: u8 = 10;
/// The cards dealt at the start.
const DEALT: u8 = 54;

/// The suits of the 104 cards, and how often each run of them is there.
pub(super) fn deck(suits: SpiderSuits) -> (&'static [Suit], u8) {
    match suits {
        SpiderSuits::One => (&SUITS[..1], 8),
        SpiderSuits::Two => (&SUITS[..2], 4),
        SpiderSuits::Four => (&SUITS, 2),
    }
}

/// Whether `upper` moves with `lower`, their ranks apart.
pub(crate) fn fits(lower: Card, upper: Card) -> bool {
    lower.suit == upper.suit
}

pub(super) fn deal(table: &mut Table) {
    for card in 0..DEALT {
        table.shift(Pile::Stock, Pile::Column(card % COLUMNS), 1);
    }
    for column in 0..COLUMNS {
        let pile = Pile::Column(column);
        table.set_down(pile, table.len(pile) - 1);
    }
}

pub(super) fn allows(table: &Table, mv: Move) -> Result<(), Refusal> {
    let (from, to, count) = match mv {
        Move::Carry { from: from @ Pile::Column(a), to: to @ Pile::Column(b), count }
            if a < COLUMNS && b < COLUMNS && a != b =>
        {
            (from, to, count)
        }
        Move::Stock => {
            if table.len(Pile::Stock) == 0 {
                return Err(Refusal::StockEmpty);
            }
            let bare = (0..COLUMNS).any(|n| table.len(Pile::Column(n)) == 0);
            return if bare { Err(Refusal::EmptyColumn) } else { Ok(()) };
        }
        _ => return Err(Refusal::NoSuchMove),
    };
    let first = table.held(from, count)?[0];
    if count > table.run_of(from, fits) {
        return Err(Refusal::NotARun);
    }
    match table.top(to) {
        Some(top) if top.rank != first.rank + 1 => Err(Refusal::WrongRank),
        _ => Ok(()),
    }
}

pub(super) fn play(table: &mut Table, mv: Move, events: Sink<'_>) {
    match mv {
        Move::Carry { from, to, count } => {
            table.carry(from, to, count, events);
            table.turn_top(from, events);
            take_run(table, to, events);
        }
        Move::Stock => {
            let dealt = table.len(Pile::Stock).min(COLUMNS);
            for column in 0..dealt {
                table.carry(Pile::Stock, Pile::Column(column), 1, events);
            }
            for column in 0..dealt {
                take_run(table, Pile::Column(column), events);
            }
        }
        Move::Pair { .. } => {}
    }
}

/// Takes a run from king to ace off the top of a column.
fn take_run(table: &mut Table, from: Pile, events: Sink<'_>) {
    let whole = KING - ACE + 1;
    let Some(last) = table.top(from) else { return };
    if last.rank != ACE || table.run_of(from, fits) < whole {
        return;
    }
    let Some(to) = (0..8).map(Pile::Foundation).find(|&pile| table.len(pile) == 0) else {
        return;
    };
    table.shift(from, to, whole);
    events(Event::Run { suit: last.suit, from, to });
    table.turn_top(from, events);
}

/// The run of a column put on the next higher card of its suit.
pub(super) fn finishing(table: &Table) -> Option<Move> {
    (0..COLUMNS).map(Pile::Column).find_map(|from| {
        let count = table.run_of(from, fits);
        let first = *table.held(from, count).ok()?.first()?;
        (0..COLUMNS).map(Pile::Column).find_map(|to| {
            let top = table.top(to)?;
            let joins = to != from && top.suit == first.suit && top.rank == first.rank + 1;
            joins.then_some(Move::Carry { from, to, count })
        })
    })
}
