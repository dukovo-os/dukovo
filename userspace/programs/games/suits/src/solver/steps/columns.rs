// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The steps of Klondike, FreeCell and Spider, which move runs between
//! columns.

use super::{Step, worth};
use crate::rules::{Card, KING, Move, Pile, SUITS, Suit, Table, klondike_fits, spider_fits};

/// Ranked steps; the higher is tried first.
type Ranked = Vec<(i32, Step)>;

/// Whether a card can go to its foundation and never be wanted again: both
/// cards of the other color that could lie on it are on theirs or nearly.
fn safe(table: &Table, card: Card) -> bool {
    let on = |suit: Suit| table.len(Pile::of(suit));
    let other_color = SUITS.iter().filter(|suit| suit.is_red() != card.suit.is_red());
    let same_color =
        SUITS.iter().filter(|&&suit| suit.is_red() == card.suit.is_red() && suit != card.suit);
    card.rank <= 2
        || (other_color.into_iter().all(|&suit| on(suit) + 1 >= card.rank)
            && same_color.into_iter().all(|&suit| on(suit) + 2 >= card.rank))
}

/// The move of a safe card to its foundation from one of `from`, if the
/// rules allow one.
fn safe_move(table: &Table, from: impl Iterator<Item = Pile>) -> Option<Move> {
    from.filter_map(|from| {
        let card = table.top(from)?;
        let mv = Move::Carry { from, to: Pile::of(card.suit), count: 1 };
        (safe(table, card) && table.why_not(mv).is_none()).then_some(mv)
    })
    .next()
}

/// Every allowed move of runs from the columns onto other columns. `fits`
/// says whether a card moves with the one under it. Of the empty columns only
/// the first is moved to, and a whole column is not: both give a position that
/// is there already.
fn between_columns(
    table: &Table,
    columns: u8,
    fits: fn(Card, Card) -> bool,
    mut each: impl FnMut(Pile, Pile, u8),
) {
    let empty = (0..columns).map(Pile::Column).find(|&pile| table.len(pile) == 0);
    let tops: [Option<Card>; 10] = std::array::from_fn(|n| {
        if n < usize::from(columns) { table.top(Pile::Column(n as u8)) } else { None }
    });
    for from in (0..columns).map(Pile::Column) {
        let cards = table.pile(from);
        for count in 1..=table.run_of(from, fits) {
            let first = cards[cards.len() - usize::from(count)];
            for to in (0..columns).map(Pile::Column) {
                let worth_asking = match tops[usize::from(to_number(to))] {
                    Some(top) => to != from && top.rank == first.rank + 1,
                    None => Some(to) == empty && usize::from(count) < cards.len(),
                };
                if worth_asking && table.why_not(Move::Carry { from, to, count }).is_none() {
                    each(from, to, count);
                }
            }
        }
    }
}

fn to_number(pile: Pile) -> u8 {
    match pile {
        Pile::Column(n) => n,
        _ => 0,
    }
}

/// The card left on top of a column when `count` are taken, if it is face up.
fn under(table: &Table, from: Pile, count: u8) -> Option<Card> {
    let cards = table.pile(from);
    let left = cards.len() - usize::from(count);
    (left > usize::from(table.down(from))).then(|| cards[left - 1])
}

pub(super) fn takes_next(table: &Table, card: Card) -> bool {
    table.len(Pile::of(card.suit)) + 1 == card.rank
}

pub(super) fn klondike(table: &Table, draw_one: bool, out: &mut Ranked) {
    let columns = (0..7).map(Pile::Column);
    // A turned card taken early would shift which cards three turns bring up.
    let waste = draw_one.then_some(Pile::Waste);
    if let Some(mv) = safe_move(table, columns.clone().chain(waste)) {
        out.push((0, Step::plain(mv)));
        return;
    }
    let turns_one =
        |from: Pile, count: u8| table.down(from) > 0 && table.len(from) - count == table.down(from);
    let deep = |from: Pile| i32::from(table.down(from));
    for from in columns.clone() {
        if let Some(card) = table.top(from) {
            let mv = Move::Carry { from, to: Pile::of(card.suit), count: 1 };
            if table.why_not(mv).is_none() {
                let rank = if turns_one(from, 1) { 1000 + deep(from) } else { 800 };
                out.push((rank, Step::plain(mv)));
            }
        }
    }
    between_columns(table, 7, klondike_fits, |from, to, count| {
        let rank = if turns_one(from, count) {
            900 + deep(from)
        } else if count == table.len(from) {
            600
        } else if under(table, from, count).is_some_and(|card| takes_next(table, card)) {
            650
        } else {
            100
        };
        out.push((rank, Step::plain(Move::Carry { from, to, count })));
    });
    for suit in SUITS {
        for to in columns.clone() {
            let mv = Move::Carry { from: Pile::of(suit), to, count: 1 };
            if table.why_not(mv).is_none() {
                out.push((10, Step::plain(mv)));
            }
        }
    }
    talon(table, draw_one, out);
}

/// A step for each card the stock can bring to the top of the turned cards,
/// and each place it goes to.
fn talon(table: &Table, draw_one: bool, out: &mut Ranked) {
    let cards = u32::from(table.len(Pile::Stock) + table.len(Pile::Waste));
    let at_once = if draw_one { 1 } else { 3 };
    // Once to the end of the stock and once round again.
    let most = if cards == 0 { 0 } else { 2 * (cards.div_ceil(at_once) + 1) };
    let mut turned = *table;
    let mut met: u64 = 0;
    for turns in 0..most {
        if let Some(card) = turned.top(Pile::Waste) {
            let bit = 1 << (card.suit as u32 * u32::from(KING) + u32::from(card.rank) - 1);
            if met & bit == 0 {
                met |= bit;
                let places = std::iter::once(Pile::of(card.suit)).chain((0..7).map(Pile::Column));
                let mut into_empty = false;
                for to in places {
                    let mv = Move::Carry { from: Pile::Waste, to, count: 1 };
                    if turned.why_not(mv).is_some() {
                        continue;
                    }
                    let empty = matches!(to, Pile::Column(_)) && turned.len(to) == 0;
                    if empty && std::mem::replace(&mut into_empty, true) {
                        continue;
                    }
                    let rank = if matches!(to, Pile::Foundation(_)) { 700 } else { 300 };
                    let turns = turns as u8;
                    out.push((rank - i32::from(turns), Step { turns, mv }));
                }
            }
        }
        turned.make(Move::Stock, &mut |_| {});
    }
}

pub(super) fn freecell(table: &Table, out: &mut Ranked) {
    let columns = (0..8).map(Pile::Column);
    let cells = (0..4).map(Pile::Cell);
    if let Some(mv) = safe_move(table, columns.clone().chain(cells.clone())) {
        out.push((0, Step::plain(mv)));
        return;
    }
    let mut add = |mv: Move| {
        if table.why_not(mv).is_none() {
            let mut next = *table;
            next.make(mv, &mut |_| {});
            out.push((worth::freecell(&next), Step::plain(mv)));
        }
    };
    let free = cells.clone().find(|&cell| table.len(cell) == 0);
    let empty = columns.clone().find(|&pile| table.len(pile) == 0);
    for from in columns.clone().chain(cells) {
        let Some(card) = table.top(from) else { continue };
        add(Move::Carry { from, to: Pile::of(card.suit), count: 1 });
        if let Pile::Column(_) = from {
            if let Some(to) = free {
                add(Move::Carry { from, to, count: 1 });
            }
        } else {
            for to in columns.clone().filter(|&to| table.len(to) > 0 || Some(to) == empty) {
                add(Move::Carry { from, to, count: 1 });
            }
        }
    }
    between_columns(table, 8, klondike_fits, |from, to, count| {
        add(Move::Carry { from, to, count })
    });
}

pub(super) fn spider(table: &Table, out: &mut Ranked) {
    let mut add = |mv: Move, adjust: i32| {
        let mut next = *table;
        next.make(mv, &mut |_| {});
        out.push((worth::spider(&next) + adjust, Step::plain(mv)));
    };
    between_columns(table, 10, spider_fits, |from, to, count| {
        add(Move::Carry { from, to, count }, 0)
    });
    if table.why_not(Move::Stock).is_none() {
        // A row covers every column, so all else is tried first.
        add(Move::Stock, -100_000);
    }
}
