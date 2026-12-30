// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How near a table of Klondike, FreeCell or Spider looks to being won. The
//! weights are those that found the most of 200 numbered deals; the
//! `measure` test of the solver tries another set of them.

use super::columns::takes_next;
use crate::rules::{KING, Pile, SUITS, Table};

/// Klondike: cards home and empty columns count for a table, and cards face
/// down, the more the deeper, and cards still in the stock against it.
pub(super) fn klondike(table: &Table) -> i32 {
    let mut worth = 0;
    for suit in SUITS {
        worth += 10 * i32::from(table.len(Pile::of(suit)));
    }
    for column in (0..7).map(Pile::Column) {
        let down = i32::from(table.down(column));
        worth -= 20 * down + down * down;
        if table.len(column) == 0 {
            worth += 15;
        }
    }
    worth - 5 * i32::from(table.len(Pile::Stock) + table.len(Pile::Waste))
}

/// FreeCell: cards home and places free count for a table, and cards out of
/// order and low cards buried against it.
pub(super) fn freecell(table: &Table) -> i32 {
    let mut worth = 0;
    for suit in SUITS {
        worth += 30 * i32::from(table.len(Pile::of(suit)));
    }
    for cell in (0..4).map(Pile::Cell) {
        worth += if table.len(cell) == 0 { 12 } else { 0 };
    }
    for column in (0..8).map(Pile::Column) {
        let cards = table.pile(column);
        if cards.is_empty() {
            worth += 40;
        }
        for (at, card) in cards.iter().enumerate() {
            if at > 0 {
                let below = cards[at - 1];
                if below.rank < card.rank {
                    worth -= 9;
                } else if below.rank != card.rank + 1 || below.suit.is_red() == card.suit.is_red() {
                    worth -= 4;
                }
            }
            if takes_next(table, *card) {
                worth -= 5 * (cards.len() - 1 - at) as i32;
            }
        }
    }
    worth
}

/// Spider: finished runs, empty columns and long runs of a suit count for a
/// table, and cards face down and breaks in the order against it.
pub(super) fn spider(table: &Table) -> i32 {
    let mut worth = 0;
    for n in 0..8 {
        worth += if table.len(Pile::Foundation(n)) > 0 { 2_000 } else { 0 };
    }
    for column in (0..10).map(Pile::Column) {
        let cards = table.pile(column);
        let down = usize::from(table.down(column));
        if cards.is_empty() {
            worth += 100;
        }
        worth -= 45 * down as i32;
        // Each joint of a suit counts more the longer the run already is.
        let mut joints = 0;
        for two in cards[down..].windows(2) {
            let (below, above) = (two[0], two[1]);
            if below.rank != above.rank + 1 {
                joints = 0;
                worth -= 12;
            } else if below.suit != above.suit {
                joints = 0;
                worth += 4;
            } else {
                joints += 1;
                worth += 20 + i32::from(below.rank) + 20 * joints;
            }
        }
        // A column under a king is as good as settled.
        if down == 0 && cards.first().is_some_and(|card| card.rank == KING) {
            worth += 15;
        }
    }
    worth
}
