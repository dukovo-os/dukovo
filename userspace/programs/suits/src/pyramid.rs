// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pyramid: 28 cards face up in seven rows, a stock, a waste and a
//! discard pile.
//!
//! The pyramid's places are numbered row by row from the top, a row `r`
//! having `r + 1` places ([`PileKind::Column`] 0 to 27), each a pile of its
//! own holding one card or none. A card is covered by the two cards of the
//! row below that overlap it ([`COVERED_BY`]) and is free when neither is
//! left. The discard pile is [`PileKind::Foundation`] 0.
//!
//! A free card is a king, which goes to the discard pile alone
//! ([`Move::Carry`]), or one of a [`Move::Pair`] whose values add up to 13
//! (ace 1, jack 11, queen 12). The top card of the waste is free too, so it
//! pairs with a card of the pyramid; two cards of the waste and stock never
//! pair. The stock turns one card at a time onto the waste and, when it is
//! empty, takes the waste back as often as the passes the player chose
//! allow. A card covered only by its partner is not free, so the two do not
//! pair.
//!
//! The score is 5 for each pair or king taken, 25 for each row cleared and
//! 500 for the whole pyramid. The game is won when the pyramid is gone and
//! lost when no pair, king or turn of the stock can lead anywhere.

use serde::{Deserialize, Serialize};

use crate::cards::{Card, Rank, shuffle, standard_deck};
use crate::rules::{Done, Effect, Move, PileId, PileKind, Rules, Status, Table};

const STOCK: PileId = PileId::new(PileKind::Stock, 0);
const WASTE: PileId = PileId::new(PileKind::Waste, 0);
/// The discard pile.
pub const DISCARD: PileId = PileId::new(PileKind::Foundation, 0);
/// The places of the pyramid.
pub const PLACES: usize = 28;
/// The rows of the pyramid.
pub const ROWS: usize = 7;
/// The places that are covered by others: all but the bottom row's.
const COVERED: usize = PLACES - ROWS;
/// What two cards must add up to.
const TOTAL: u8 = 13;
/// What a pair or a king is worth, a row cleared and the whole pyramid.
const PAIR_POINTS: i32 = 5;
const ROW_POINTS: i32 = 25;
const PYRAMID_POINTS: i32 = 500;

/// The two places that cover each place above the bottom row.
const COVERED_BY: [[u8; 2]; COVERED] = covered_by();

/// How many times the stock is gone through.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum Passes {
    /// The stock is turned through once.
    One,
    /// Three times: the waste goes back to the stock twice.
    Three,
    /// As often as the player likes.
    Unlimited,
}

impl Passes {
    /// The number of times the stock is gone through, or `None` for as
    /// often as the player likes.
    #[must_use]
    pub fn count(self) -> Option<u32> {
        match self {
            Passes::One => Some(1),
            Passes::Three => Some(3),
            Passes::Unlimited => None,
        }
    }
}

/// The choices of a Pyramid game.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Options {
    /// How many times the stock is gone through.
    pub passes: Passes,
}

/// A game of Pyramid.
#[derive(Clone, Debug)]
pub struct Pyramid {
    table: Table,
    options: Options,
    score: i32,
    recycles: u32,
    moves: u32,
}

/// The table of covering places, made once at compile time.
const fn covered_by() -> [[u8; 2]; COVERED] {
    let mut table = [[0; 2]; COVERED];
    let mut row = 0;
    while row < ROWS - 1 {
        let first = row * (row + 1) / 2;
        let below = (row + 1) * (row + 2) / 2;
        let mut at = 0;
        while at <= row {
            table[first + at] = [(below + at) as u8, (below + at + 1) as u8];
            at += 1;
        }
        row += 1;
    }
    table
}

/// The pile of place `index`.
fn place_id(index: usize) -> PileId {
    // A place number is below 28.
    PileId::new(PileKind::Column, index as u8)
}

/// The row of place `index` and where its middle lies across the table, in
/// widths of a card: the bottom row's places have the middles 0 to 6.
#[must_use]
pub fn spot(index: usize) -> (usize, f32) {
    let row = (0..ROWS).find(|&row| index < (row + 1) * (row + 2) / 2).unwrap_or(ROWS - 1);
    let at = index - row * (row + 1) / 2;
    (row, at as f32 + (ROWS - 1 - row) as f32 / 2.0)
}

/// The row the place `index` is in.
#[must_use]
pub fn row_of(index: usize) -> usize {
    spot(index).0
}

/// The places that cover place `index`.
fn covering(index: usize) -> &'static [u8] {
    COVERED_BY.get(index).map_or(&[], |pair| pair.as_slice())
}

/// Whether place `index` of `table` holds a card that nothing covers.
fn is_free(table: &Table, index: usize) -> bool {
    !table.pile(place_id(index)).is_empty()
        && covering(index).iter().all(|&over| table.pile(place_id(usize::from(over))).is_empty())
}

/// The piles of `table` whose top card is free: the pyramid's places that
/// nothing covers, row by row from the left, then the waste if it holds a
/// card.
#[must_use]
pub fn free_piles(table: &Table) -> Vec<PileId> {
    let mut free: Vec<PileId> =
        (0..PLACES).filter(|&index| is_free(table, index)).map(place_id).collect();
    if !table.pile(WASTE).is_empty() {
        free.push(WASTE);
    }
    free
}

/// The top card of `table`'s pile `id` when it is free.
fn free_card(table: &Table, id: PileId) -> Option<Card> {
    let index = usize::from(id.number);
    match id.kind {
        PileKind::Column if index < PLACES && is_free(table, index) => {
            table.pile(id).top().map(|slot| slot.card)
        }
        PileKind::Waste if id == WASTE => table.pile(WASTE).top().map(|slot| slot.card),
        _ => None,
    }
}

impl Pyramid {
    /// The game that `seed` deals: the shuffled deck's first 28 cards go
    /// face up to the pyramid, row by row, and the other 24 to the stock.
    #[must_use]
    pub fn new(seed: u64, options: Options) -> Pyramid {
        let mut deck = standard_deck();
        shuffle(&mut deck, seed);
        let mut table = Table::new([1, 1, 1, 0, PLACES]);
        let stock = deck.split_off(PLACES);
        for (index, card) in deck.into_iter().enumerate() {
            table.pile_mut(place_id(index)).push(card, true);
        }
        for card in stock {
            table.pile_mut(STOCK).push(card, false);
        }
        Pyramid { table, options, score: 0, recycles: 0, moves: 0 }
    }

    /// A game on a hand-made table.
    #[cfg(test)]
    pub(crate) fn from_table(table: Table, options: Options) -> Pyramid {
        Pyramid { table, options, score: 0, recycles: 0, moves: 0 }
    }

    /// The choices the game was dealt with.
    #[must_use]
    pub fn options(&self) -> Options {
        self.options
    }

    /// How many cards are left in the pyramid.
    #[must_use]
    pub fn cards_left(&self) -> usize {
        (0..PLACES).filter(|&index| !self.table.pile(place_id(index)).is_empty()).count()
    }

    /// How many times the stock can still be gone through, counting the
    /// one under way, or `None` when it can be as often as the player
    /// likes.
    #[must_use]
    pub fn passes_left(&self) -> Option<u32> {
        self.options.passes.count().map(|passes| passes.saturating_sub(self.recycles))
    }

    /// Whether the waste may go back to the stock once more.
    fn may_recycle(&self) -> bool {
        self.passes_left().is_none_or(|left| left > 1)
    }

    /// The top card of `id` if it is free, as the rules count free cards.
    #[must_use]
    pub fn free_card(&self, id: PileId) -> Option<Card> {
        free_card(&self.table, id)
    }

    fn pair_allowed(&self, a: PileId, b: PileId) -> bool {
        match (self.free_card(a), self.free_card(b)) {
            (Some(one), Some(other)) => a != b && one.rank.number() + other.rank.number() == TOTAL,
            _ => false,
        }
    }

    fn king_allowed(&self, from: PileId, to: PileId, count: usize) -> bool {
        to == DISCARD
            && count == 1
            && self.free_card(from).is_some_and(|card| card.rank == Rank::King)
    }

    /// Adds what taking the card of place `from` is worth beyond the pair:
    /// a row that is empty now.
    fn score_row_cleared(&mut self, from: PileId) {
        if from.kind != PileKind::Column {
            return;
        }
        let row = row_of(usize::from(from.number));
        let empty = (0..PLACES)
            .filter(|&index| row_of(index) == row)
            .all(|index| self.table.pile(place_id(index)).is_empty());
        if empty {
            self.score += ROW_POINTS;
        }
    }

    /// Takes the top card of `from` to the discard pile.
    fn discard(&mut self, from: PileId) {
        self.table.carry(from, DISCARD, 1);
        self.score_row_cleared(from);
    }

    fn turn_stock(&mut self) -> Effect {
        if let Some(slot) = self.table.pile_mut(STOCK).pop() {
            self.table.pile_mut(WASTE).push(slot.card, true);
            return Effect::Stocked { moved: 1, runs_off: Vec::new() };
        }
        let waste = self.table.pile(WASTE).len();
        for _ in 0..waste {
            if let Some(slot) = self.table.pile_mut(WASTE).pop() {
                self.table.pile_mut(STOCK).push(slot.card, false);
            }
        }
        self.recycles += 1;
        // The waste is at most the 24 cards of the stock.
        Effect::Stocked { moved: waste as u8, runs_off: Vec::new() }
    }

    /// Whether the cards that can still come to the top of the waste hold
    /// a king or a partner of a card of the pyramid that is free now.
    fn stock_can_help(&self) -> bool {
        let free: Vec<u8> = (0..PLACES)
            .filter(|&index| is_free(&self.table, index))
            .filter_map(|index| self.table.pile(place_id(index)).top())
            .map(|slot| slot.card.rank.number())
            .collect();
        let waste = if self.may_recycle() { self.table.pile(WASTE).cards() } else { &[] };
        self.table.pile(STOCK).cards().iter().chain(waste).any(|slot| {
            let rank = slot.card.rank.number();
            rank == TOTAL || free.contains(&(TOTAL - rank))
        })
    }
}

impl Rules for Pyramid {
    fn table(&self) -> &Table {
        &self.table
    }

    fn allows(&self, mv: Move) -> bool {
        match mv {
            Move::Stock => {
                !self.table.pile(STOCK).is_empty()
                    || (!self.table.pile(WASTE).is_empty() && self.may_recycle())
            }
            Move::Carry { from, to, count } => self.king_allowed(from, to, usize::from(count)),
            Move::Pair { a, b } => self.pair_allowed(a, b),
        }
    }

    fn legal_moves(&self) -> Vec<Move> {
        let mut moves = Vec::new();
        if self.allows(Move::Stock) {
            moves.push(Move::Stock);
        }
        let free = free_piles(&self.table);
        for (place, &a) in free.iter().enumerate() {
            if self.king_allowed(a, DISCARD, 1) {
                moves.push(Move::Carry { from: a, to: DISCARD, count: 1 });
            }
            for &b in &free[place + 1..] {
                if self.pair_allowed(a, b) {
                    moves.push(Move::Pair { a, b });
                }
            }
        }
        moves
    }

    fn perform(&mut self, mv: Move) -> Done {
        let score_before = self.score;
        let effect = match mv {
            Move::Carry { from, .. } => {
                self.score += PAIR_POINTS;
                self.discard(from);
                Effect::Carried { turned: false, runs_off: Vec::new() }
            }
            Move::Pair { a, b } => {
                self.score += PAIR_POINTS;
                self.discard(a);
                self.discard(b);
                Effect::Paired
            }
            Move::Stock => self.turn_stock(),
        };
        if self.cards_left() == 0 && matches!(mv, Move::Carry { .. } | Move::Pair { .. }) {
            self.score += PYRAMID_POINTS;
        }
        self.moves += 1;
        Done { mv, score_before, effect }
    }

    fn undo(&mut self, done: &Done) {
        match (&done.mv, &done.effect) {
            (&Move::Carry { from, .. }, Effect::Carried { .. }) => {
                self.table.carry(DISCARD, from, 1);
            }
            (&Move::Pair { a, b }, Effect::Paired) => {
                self.table.carry(DISCARD, b, 1);
                self.table.carry(DISCARD, a, 1);
            }
            (Move::Stock, &Effect::Stocked { moved, .. }) => {
                // A turn leaves at least one card on the waste, and a pass
                // through the stock leaves it empty.
                let recycled = self.table.pile(WASTE).is_empty();
                for _ in 0..moved {
                    if recycled {
                        if let Some(slot) = self.table.pile_mut(STOCK).pop() {
                            self.table.pile_mut(WASTE).push(slot.card, true);
                        }
                    } else if let Some(slot) = self.table.pile_mut(WASTE).pop() {
                        self.table.pile_mut(STOCK).push(slot.card, false);
                    }
                }
                if recycled {
                    self.recycles -= 1;
                }
            }
            _ => unreachable!("a Pyramid move has the effect Pyramid gives it"),
        }
        self.score = done.score_before;
        self.moves -= 1;
    }

    fn is_won(&self) -> bool {
        self.cards_left() == 0
    }

    fn status(&self) -> Status {
        if self.is_won() {
            return Status::Won;
        }
        let only_turns = self.legal_moves().iter().all(|mv| *mv == Move::Stock);
        if only_turns && !self.stock_can_help() { Status::Lost } else { Status::Playing }
    }

    fn score(&self) -> Option<i32> {
        Some(self.score)
    }

    fn moves_made(&self) -> u32 {
        self.moves
    }

    fn key(&self) -> u128 {
        self.table.key(&[], &[], u64::from(self.recycles))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::History;
    use crate::testing::{card, card_ids, random_plays_undo_and_redo, table};

    const THREE: Options = Options { passes: Passes::Three };
    const ONE: Options = Options { passes: Passes::One };
    const UNLIMITED: Options = Options { passes: Passes::Unlimited };

    /// A position from the stock, the waste, the discard pile and the
    /// pyramid's places given as (place, card) pairs; the other places are
    /// empty.
    fn position(stock: &str, waste: &str, places: &[(usize, &str)], options: Options) -> Pyramid {
        let mut spec =
            vec![(PileKind::Stock, stock), (PileKind::Waste, waste), (PileKind::Foundation, "")];
        for index in 0..PLACES {
            let cards = places.iter().find(|(at, _)| *at == index).map_or("", |(_, cards)| *cards);
            spec.push((PileKind::Column, cards));
        }
        Pyramid::from_table(table(&spec), options)
    }

    fn from(index: usize) -> PileId {
        place_id(index)
    }

    fn pair(a: PileId, b: PileId) -> Move {
        Move::Pair { a, b }
    }

    fn take_king(from: PileId) -> Move {
        Move::Carry { from, to: DISCARD, count: 1 }
    }

    /// The bottom row's places, 21 to 27.
    const BOTTOM: usize = 21;

    #[test]
    fn a_deal_has_seven_rows_face_up_24_cards_in_the_stock_and_an_empty_waste_and_discard() {
        let game = Pyramid::new(4, THREE);
        let table = game.table();
        for index in 0..PLACES {
            let pile = table.pile(place_id(index));
            assert_eq!((pile.len(), pile.up_count()), (1, 1), "place {index}");
        }
        assert_eq!(table.pile(STOCK).len(), 24);
        assert_eq!(table.pile(STOCK).up_count(), 0);
        assert!(table.pile(WASTE).is_empty() && table.pile(DISCARD).is_empty());
        assert_eq!(card_ids(table).len(), 52);
        assert_eq!(game.score(), Some(0));
        assert_eq!(game.status(), Status::Playing);
        assert_eq!(game.passes_left(), Some(3));
        let rows: Vec<usize> = (0..ROWS)
            .map(|row| (0..PLACES).filter(|&index| row_of(index) == row).count())
            .collect();
        assert_eq!(rows, [1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn a_seed_gives_the_same_deal() {
        assert_eq!(Pyramid::new(9, THREE).table(), Pyramid::new(9, THREE).table());
        assert_ne!(Pyramid::new(9, THREE).table(), Pyramid::new(10, THREE).table());
    }

    #[test]
    fn each_card_is_covered_by_the_two_cards_of_the_next_row_that_overlap_it() {
        for index in 0..PLACES {
            let (row, across) = spot(index);
            let overlapping: Vec<u8> = (0..PLACES)
                .filter(|&other| {
                    let (below, over) = spot(other);
                    below == row + 1 && (over - across).abs() < 0.9
                })
                .map(|other| other as u8)
                .collect();
            assert_eq!(covering(index), overlapping.as_slice(), "place {index}");
        }
        assert_eq!(spot(0), (0, 3.0));
        assert_eq!(spot(27), (6, 6.0));
    }

    #[test]
    fn only_the_uncovered_cards_and_the_waste_top_are_free() {
        let game = position("", "9C", &[(0, "AS"), (1, "2S"), (2, "3S"), (4, "4S")], THREE);
        // Place 4 covers places 1 and 2, which are not free while it is
        // there, and so is the top card above them.
        assert_eq!(free_piles(game.table()), [from(4), WASTE]);
        let clear = position("", "", &[(0, "AS"), (1, "2S")], THREE);
        assert_eq!(free_piles(clear.table()), [from(1)]);
    }

    #[test]
    fn two_free_cards_that_add_up_to_13_make_a_pair_and_no_others() {
        let game = position(
            "",
            "5C",
            &[(25, "6H"), (26, "7D"), (27, "8S"), (24, "QS"), (23, "AC")],
            THREE,
        );
        assert!(game.allows(pair(from(25), from(26))), "6 and 7");
        assert!(game.allows(pair(from(26), from(25))), "the order does not matter");
        assert!(game.allows(pair(WASTE, from(27))), "5 and 8, the waste top and a card");
        assert!(game.allows(pair(from(27), WASTE)));
        assert!(game.allows(pair(from(24), from(23))), "queen and ace");
        assert!(!game.allows(pair(from(25), from(27))), "6 and 8");
        assert!(!game.allows(pair(from(25), from(25))), "a card is not its own partner");
        assert!(!game.allows(pair(from(25), from(22))), "an empty place has no card");
        assert!(!game.allows(pair(STOCK, from(25))));
        assert!(!game.allows(pair(DISCARD, from(25))));
    }

    #[test]
    fn a_covered_card_does_not_pair_even_with_its_partner_covering_it() {
        let game = position("", "", &[(15, "6S"), (21, "7H"), (22, "KD")], THREE);
        assert!(!game.allows(pair(from(15), from(21))), "place 15 is covered by 21 and 22");
        let one_left = position("", "", &[(15, "6S"), (21, "7H")], THREE);
        assert!(!one_left.allows(pair(from(15), from(21))), "the partner covering it is no help");
    }

    #[test]
    fn a_free_king_goes_alone_and_a_covered_one_does_not() {
        let game =
            position("", "KH", &[(0, "KS"), (1, "2S"), (2, "3S"), (BOTTOM + 5, "KD")], THREE);
        assert!(game.allows(take_king(WASTE)));
        assert!(game.allows(take_king(from(BOTTOM + 5))));
        assert!(!game.allows(take_king(from(0))), "the pyramid's top card is covered");
        assert!(!game.allows(take_king(from(1))), "a 2 is no king");
        assert!(!game.allows(Move::Carry { from: WASTE, to: from(3), count: 1 }));
        assert!(!game.allows(Move::Carry { from: WASTE, to: DISCARD, count: 2 }));
    }

    #[test]
    fn taking_cards_scores_5_for_each_pair_or_king_and_25_for_a_row() {
        let mut game =
            position("", "", &[(25, "6H"), (26, "7D"), (BOTTOM, "KS"), (22, "AC")], THREE);
        game.play(take_king(from(BOTTOM))).unwrap();
        assert_eq!(game.score(), Some(5), "its row still has cards");
        game.play(pair(from(25), from(26))).unwrap();
        assert_eq!(game.score(), Some(10), "place 22 is still in the row");
        assert_eq!(game.table().pile(DISCARD).len(), 3);
        let mut row = position("", "", &[(25, "6H"), (26, "7D"), (3, "AS")], THREE);
        row.play(pair(from(25), from(26))).unwrap();
        assert_eq!(row.score(), Some(5 + 25), "the bottom row is empty");
    }

    #[test]
    fn undoing_a_pair_gives_back_its_points() {
        let mut game = position("", "", &[(25, "6H"), (26, "7D"), (21, "2S"), (22, "AS")], THREE);
        let done = game.play(pair(from(25), from(26))).unwrap();
        assert_eq!(game.score(), Some(5), "places 21 and 22 are still there");
        game.undo(&done);
        assert_eq!(game.score(), Some(0));
    }

    #[test]
    fn a_pair_from_two_rows_scores_each_row_it_empties() {
        let mut game = position("", "", &[(0, "6H"), (9, "7D")], THREE);
        game.play(pair(from(0), from(9))).unwrap();
        assert_eq!(game.score(), Some(5 + 25 + 25 + 500));
    }

    #[test]
    fn clearing_the_pyramid_scores_500() {
        let mut game = position("", "6D", &[(BOTTOM, "7S")], THREE);
        game.play(pair(WASTE, from(BOTTOM))).unwrap();
        assert_eq!(game.score(), Some(5 + 25 + 500));
        assert!(game.is_won());
    }

    #[test]
    fn the_stock_turns_a_card_and_goes_back_for_as_many_passes_as_chosen() {
        let mut game = position("~2S ~3S", "", &[(BOTTOM, "9S")], THREE);
        game.play(Move::Stock).unwrap();
        game.play(Move::Stock).unwrap();
        assert!(game.table().pile(STOCK).is_empty());
        assert_eq!(game.table().pile(WASTE).len(), 2);
        assert_eq!(game.passes_left(), Some(3));
        game.play(Move::Stock).unwrap();
        assert_eq!(game.table().pile(STOCK).len(), 2);
        assert!(game.table().pile(WASTE).is_empty());
        assert_eq!(game.table().pile(STOCK).top().unwrap().card, card("3S"), "the order is kept");
        assert_eq!(game.passes_left(), Some(2));
    }

    #[test]
    fn one_pass_never_goes_back_three_go_back_twice_and_unlimited_always() {
        for (options, most) in [(ONE, Some(1)), (THREE, Some(5)), (UNLIMITED, None)] {
            let mut game = position("~2S", "", &[(BOTTOM, "9S")], options);
            while game.moves_made() < 20 && game.allows(Move::Stock) {
                game.play(Move::Stock).unwrap();
            }
            // A turn, then a pass back and a turn for each pass allowed.
            assert_eq!(game.moves_made(), most.unwrap_or(20), "{options:?}");
        }
    }

    #[test]
    fn undoing_a_pass_through_the_stock_puts_back_the_waste_and_the_pass() {
        let mut game = position("~2S", "3S 4S", &[(BOTTOM, "9S")], THREE);
        let start = game.table().clone();
        let done = game.play(Move::Stock).unwrap();
        assert_eq!(game.passes_left(), Some(3), "a card was turned, not a pass made");
        game.undo(&done);
        assert_eq!(game.table(), &start);
        let mut empty = position("", "3S 4S", &[(BOTTOM, "9S")], THREE);
        let start = empty.table().clone();
        let done = empty.play(Move::Stock).unwrap();
        assert_eq!(empty.passes_left(), Some(2));
        assert_eq!(empty.table().pile(STOCK).len(), 2);
        empty.undo(&done);
        assert_eq!(empty.table(), &start);
        assert_eq!(empty.passes_left(), Some(3));
    }

    #[test]
    fn the_game_is_lost_only_when_nothing_in_reach_can_pair_or_go_alone() {
        let stuck = position("", "2S", &[(BOTTOM, "9S"), (22, "5C")], ONE);
        assert_eq!(stuck.status(), Status::Lost);
        let turn_helps = position("~4S", "2S", &[(BOTTOM, "9S"), (22, "5C")], ONE);
        assert_eq!(turn_helps.status(), Status::Playing, "the 4 pairs with the 9");
        let king_waits = position("~KS", "2S", &[(BOTTOM, "9S"), (22, "5C")], ONE);
        assert_eq!(king_waits.status(), Status::Playing);
        let no_help = position("~2D", "3S", &[(BOTTOM, "9S"), (22, "5C")], ONE);
        assert_eq!(no_help.status(), Status::Lost);
        let comes_round = position("", "4S 2S", &[(BOTTOM, "9S"), (22, "5C")], THREE);
        assert_eq!(comes_round.status(), Status::Playing, "the waste goes back and the 4 comes up");
        let used_up = position("", "4S 2S", &[(BOTTOM, "9S"), (22, "5C")], ONE);
        assert_eq!(used_up.status(), Status::Lost, "no pass is left to go round again");
        let pair_now = position("", "4S", &[(BOTTOM, "9S")], ONE);
        assert_eq!(pair_now.status(), Status::Playing);
    }

    #[test]
    fn unlimited_passes_cannot_loop_for_ever_in_a_game_that_is_stuck() {
        let stuck = position("~2D", "3S", &[(BOTTOM, "9S"), (22, "5C")], UNLIMITED);
        assert_eq!(stuck.status(), Status::Lost);
    }

    #[test]
    fn foundation_moves_are_the_free_kings() {
        let game = position("", "KC", &[(BOTTOM, "KS"), (22, "2S")], THREE);
        assert_eq!(game.foundation_moves().len(), 2);
    }

    #[test]
    fn the_options_and_counts_are_kept() {
        let game = Pyramid::new(1, UNLIMITED);
        assert_eq!(game.options(), UNLIMITED);
        assert_eq!(game.passes_left(), None);
        assert_eq!(game.cards_left(), 28);
        assert_eq!(Pyramid::new(1, ONE).passes_left(), Some(1));
    }

    #[test]
    fn thousands_of_random_plays_undo_and_redo_exactly() {
        for options in [ONE, THREE, UNLIMITED] {
            random_plays_undo_and_redo(|seed| Pyramid::new(seed, options), 200, 90);
        }
    }

    #[test]
    fn history_goes_back_to_the_deal_and_forward_again() {
        let mut game = Pyramid::new(2, THREE);
        let deal = game.table().clone();
        let mut history = History::new();
        let mut played = 0;
        for _ in 0..30 {
            let moves = game.legal_moves();
            let Some(&mv) = moves.last() else { break };
            history.play(&mut game, mv).unwrap();
            played += 1;
        }
        while history.undo(&mut game).is_some() {}
        assert_eq!(game.table(), &deal);
        assert_eq!(game.score(), Some(0));
        assert_eq!(history.redoable().count(), played);
    }
}
