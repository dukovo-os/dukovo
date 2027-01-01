// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! TriPeaks: 28 cards in three peaks. A card that nothing covers goes onto
//! the turned card when it is one above or below it.
//!
//! The places are numbered row by row: 3 tops, 6, 9 and the 10 of the bottom
//! row, which lies face up from the start.

use super::table::{Sink, Table};
use super::{ACE, Choice, Event, KING, Move, Pile, Refusal};

/// The places of the peaks.
pub(super) const PLACES: u8 = 28;
/// The points for the top of a peak, and more for the third.
const PEAK: u32 = 15;
const ALL_PEAKS: u32 = 30;

/// The two places that lie on `place`; none for the bottom row.
pub(crate) fn covers(place: u8) -> Option<[u8; 2]> {
    let left = match place {
        0..3 => 3 + 2 * place,
        3..9 => 9 + 3 * ((place - 3) / 2) + (place - 3) % 2,
        9..18 => place + 9,
        _ => return None,
    };
    Some([left, left + 1])
}

/// Whether nothing lies on `place`.
pub(super) fn uncovered(table: &Table, place: u8) -> bool {
    covers(place).is_none_or(|two| two.iter().all(|&n| table.len(Pile::Column(n)) == 0))
}

/// The peaks, the first card turned, and the other 23 the stock.
pub(super) fn deal(table: &mut Table) {
    for place in 0..PLACES {
        let pile = Pile::Column(place);
        table.shift(Pile::Stock, pile, 1);
        table.set_down(pile, u8::from(covers(place).is_some()));
    }
    table.shift(Pile::Stock, Pile::Waste, 1);
}

pub(super) fn allows(table: &Table, mv: Move) -> Result<(), Refusal> {
    match mv {
        Move::Stock if table.len(Pile::Stock) > 0 => Ok(()),
        Move::Stock => Err(Refusal::StockEmpty),
        Move::Carry { from: from @ Pile::Column(place), to: Pile::Waste, count }
            if place < PLACES =>
        {
            if table.len(from) == 0 || count != 1 {
                return Err(Refusal::Empty);
            }
            if !uncovered(table, place) {
                return Err(Refusal::Covered);
            }
            let card = table.held(from, count)?[0];
            let Choice::TriPeaks { wrap } = table.choice else { return Err(Refusal::NoSuchMove) };
            let adjacent = table.top(Pile::Waste).is_some_and(|turned| {
                let apart = card.rank.abs_diff(turned.rank);
                apart == 1 || (wrap && apart == KING - ACE)
            });
            adjacent.then_some(()).ok_or(Refusal::NotAdjacent)
        }
        _ => Err(Refusal::NoSuchMove),
    }
}

pub(super) fn play(table: &mut Table, mv: Move, events: Sink<'_>) {
    let Move::Carry { from: from @ Pile::Column(place), .. } = mv else {
        if mv == Move::Stock {
            table.carry(Pile::Stock, Pile::Waste, 1, events);
            table.run = 0;
        }
        return;
    };
    table.carry(from, Pile::Waste, 1, events);
    table.run = table.run.saturating_add(1);
    table.points += u32::from(table.run);
    if place < 3 {
        table.points += PEAK;
        events(Event::Peak(place));
        if (0..3).all(|n| table.len(Pile::Column(n)) == 0) {
            table.points += ALL_PEAKS;
        }
    }
    for under in 0..place {
        let pile = Pile::Column(under);
        if table.len(pile) > 0 && uncovered(table, under) {
            table.turn_top(pile, events);
        }
    }
}
