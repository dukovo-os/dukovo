// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The steps of TriPeaks and Pyramid.

use std::sync::LazyLock;

use super::Step;
use crate::rules::{KING, Move, Pile, Table, pyramid_covers, tripeaks_covers};

/// Ranked steps; the higher is tried first.
type Ranked = Vec<(i32, Step)>;

/// Whether a card lies on `place` with none on it.
fn free(table: &Table, place: u8, covers: fn(u8) -> Option<[u8; 2]>) -> bool {
    let empty = |n: u8| table.len(Pile::Column(n)) == 0;
    !empty(place) && covers(place).is_none_or(|two| two.into_iter().all(empty))
}

/// Adds `mv` with its rank, if the rules allow it.
fn add(table: &Table, rank: i32, mv: Move, out: &mut Ranked) {
    if table.why_not(mv).is_none() {
        out.push((rank, Step::plain(mv)));
    }
}

pub(super) fn tripeaks(table: &Table, out: &mut Ranked) {
    for place in (0..28).filter(|&place| free(table, place, tripeaks_covers)) {
        let mv = Move::Carry { from: Pile::Column(place), to: Pile::Waste, count: 1 };
        // A card low in the peaks frees more than one near the top.
        add(table, 100 - i32::from(place), mv, out);
    }
    // The stock is turned when nothing else helps.
    add(table, 0, Move::Stock, out);
}

/// For each place of the pyramid, the places that lie on it, on those, and
/// so on down, one bit each.
static UNDER: LazyLock<[u32; 28]> = LazyLock::new(|| {
    let mut under = [0; 28];
    // From the last row up, so that a place's two are done before it.
    for place in (0..28_u8).rev() {
        for n in pyramid_covers(place).into_iter().flatten() {
            under[usize::from(place)] |= 1 << n | under[usize::from(n)];
        }
    }
    under
});

/// Whether some card of the pyramid can never be paired again: there are
/// fewer cards left that make 13 with its rank than cards of its rank in the
/// pyramid, or every one of them is one it lies on, or one that lies on it.
fn lost(table: &Table) -> bool {
    let mut places = [0_u32; KING as usize + 1];
    let mut spare = [0_u32; KING as usize + 1];
    for place in 0..28 {
        if let Some(card) = table.top(Pile::Column(place)) {
            places[usize::from(card.rank)] |= 1 << place;
        }
    }
    for card in table.pile(Pile::Stock).iter().chain(table.pile(Pile::Waste)) {
        spare[usize::from(card.rank)] += 1;
    }
    let short = (1..KING).any(|rank| {
        let partner = usize::from(KING - rank);
        places[usize::from(rank)].count_ones() > places[partner].count_ones() + spare[partner]
    });
    short
        || (0..28).any(|place| {
            let Some(card) = table.top(Pile::Column(place)) else { return false };
            let partner = usize::from(KING - card.rank);
            if partner == 0 || spare[partner] > 0 {
                return false;
            }
            let under = UNDER[place as usize];
            (0..28)
                .filter(|&other| places[partner] & (1 << other) != 0)
                .all(|other| under & (1 << other) != 0 || UNDER[other] & (1 << place) != 0)
        })
}

pub(super) fn pyramid(table: &Table, out: &mut Ranked) {
    if lost(table) {
        return;
    }
    let mut open = [Pile::Waste; 29];
    let mut count = 1;
    for place in (0..28).filter(|&place| free(table, place, pyramid_covers)) {
        open[count] = Pile::Column(place);
        count += 1;
    }
    let open = &open[..count];
    let king = |pile: Pile| Move::Carry { from: pile, to: Pile::Foundation(0), count: 1 };
    // Taking a free king of the pyramid only frees cards, so nothing else
    // need be tried.
    if let Some(&pile) =
        open[1..].iter().find(|&&pile| table.top(pile).is_some_and(|card| card.rank == KING))
    {
        add(table, 0, king(pile), out);
        return;
    }
    add(table, 50, king(Pile::Waste), out);
    for (at, &a) in open.iter().enumerate() {
        for &b in &open[at + 1..] {
            let rank = match (a, b) {
                (Pile::Column(a), Pile::Column(b)) => 100 + i32::from(a + b),
                _ => 50,
            };
            let thirteen = table.top(a).zip(table.top(b));
            if thirteen.is_some_and(|(x, y)| x.rank + y.rank == KING) {
                add(table, rank, Move::Pair { a, b }, out);
            }
        }
    }
    add(table, 0, Move::Stock, out);
}
