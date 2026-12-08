// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Klondike: seven columns, a stock and a waste, and four foundations.
//!
//! The piles are the stock, the waste, the foundations (number 0 holds
//! spades, then hearts, diamonds and clubs) and the columns, numbered from
//! the left. The top of the stock is the last card of its pile. A column
//! builds down in alternating colors, only a king goes to an empty column,
//! and a card turned face up in a column is the top of what is left when
//! the cards above it leave. The stock turns one or three cards at a time
//! to the waste and, when empty, takes the waste back as often as the
//! player likes.
//!
//! The standard score is 10 for a card to a foundation, 5 for a card from
//! the waste to a column, 5 for a card turned face up in a column, minus
//! 15 for a card taken back from a foundation to a column and minus 100
//! (Draw 1) or 20 (Draw 3) each time the waste goes back to the stock; it
//! never goes below 0. The time bonus of a win belongs to the play code.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::cards::{Card, Rank, shuffle, standard_deck};
use crate::rules::{Done, Effect, Move, Pile, PileId, PileKind, Rules, Slot, Status, Table};

const STOCK: PileId = PileId::new(PileKind::Stock, 0);
const WASTE: PileId = PileId::new(PileKind::Waste, 0);
const COLUMNS: usize = 7;
/// The most turns of the stock a search line holds: a few rounds of the
/// 24 cards, drawn three at a time or one.
const MOST_TURNS: usize = 80;

/// How many cards the stock turns at a time.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum Draw {
    /// One card.
    One,
    /// Three cards, the last on top.
    Three,
}

impl Draw {
    /// The number of cards.
    #[must_use]
    pub fn cards(self) -> usize {
        match self {
            Draw::One => 1,
            Draw::Three => 3,
        }
    }
}

/// Whether the game keeps a score.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum Scoring {
    /// The standard score.
    Standard,
    /// No score.
    None,
}

/// The choices of a Klondike game.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Options {
    /// One card or three at a time.
    pub draw: Draw,
    /// Whether a score is kept.
    pub scoring: Scoring,
}

/// A game of Klondike.
#[derive(Clone, Debug)]
pub struct Klondike {
    table: Table,
    options: Options,
    score: i32,
    moves: u32,
}

impl Klondike {
    /// The game that `seed` deals: the shuffled deck's first 28 cards go to
    /// the columns, row by row, and the other 24 to the stock.
    #[must_use]
    pub fn new(seed: u64, options: Options) -> Klondike {
        let mut deck = standard_deck();
        shuffle(&mut deck, seed);
        let mut table = Table::new([1, 1, 4, 0, COLUMNS]);
        let stock = deck.split_off(28);
        let places = (0..COLUMNS).flat_map(|row| (row..COLUMNS).map(move |column| (row, column)));
        for (card, (row, column)) in deck.into_iter().zip(places) {
            table.pile_mut(column_id(column)).push(card, row == column);
        }
        for card in stock {
            table.pile_mut(STOCK).push(card, false);
        }
        Klondike { table, options, score: 0, moves: 0 }
    }

    /// A game on a hand-made table.
    #[cfg(test)]
    pub(crate) fn from_table(table: Table, options: Options) -> Klondike {
        Klondike { table, options, score: 0, moves: 0 }
    }

    /// The choices the game was dealt with.
    #[must_use]
    pub fn options(&self) -> Options {
        self.options
    }

    /// Whether `card` could go onto a foundation or a column now.
    fn lands_somewhere(&self, card: Card) -> bool {
        let foundation = self.table.pile(foundation_id(card));
        if foundation.len() + 1 == usize::from(card.rank.number()) {
            return true;
        }
        self.table.of(PileKind::Column).iter().any(|column| match column.top() {
            Some(top) => card.fits_on(top.card),
            None => card.rank == Rank::King,
        })
    }

    /// The cards of the stock and the waste in the order they are turned
    /// over, as numbers: first the stock from its top, then the waste from
    /// its bottom.
    fn ring(&self) -> Vec<u64> {
        let code =
            |slot: &Slot| (slot.card.suit.index() as u64) << 4 | u64::from(slot.card.rank.number());
        let stock = self.table.pile(STOCK).cards().iter().rev();
        let waste = self.table.pile(WASTE).cards().iter();
        stock.chain(waste).map(code).collect()
    }

    fn carry_allowed(&self, from: PileId, to: PileId, count: usize) -> bool {
        let (Some(source), Some(target)) = (self.table.get(from), self.table.get(to)) else {
            return false;
        };
        if count == 0 || count > source.len() || from == to {
            return false;
        }
        let group = &source.cards()[source.len() - count..];
        let fits_source = match from.kind {
            PileKind::Column => group.iter().all(|slot| slot.up),
            PileKind::Waste | PileKind::Foundation => count == 1,
            _ => false,
        };
        if !fits_source {
            return false;
        }
        let bottom = group[0].card;
        match to.kind {
            PileKind::Foundation => {
                from.kind != PileKind::Foundation
                    && count == 1
                    && to == foundation_id(bottom)
                    && target.len() + 1 == usize::from(bottom.rank.number())
            }
            PileKind::Column => match target.top() {
                None => bottom.rank == Rank::King,
                Some(top) => top.up && bottom.fits_on(top.card),
            },
            _ => false,
        }
    }

    fn add_score(&mut self, delta: i32) {
        if self.options.scoring == Scoring::Standard {
            self.score = (self.score + delta).max(0);
        }
    }

    fn carry(&mut self, from: PileId, to: PileId, count: usize) -> Effect {
        let delta = match (from.kind, to.kind) {
            (_, PileKind::Foundation) => 10,
            (PileKind::Waste, _) => 5,
            (PileKind::Foundation, _) => -15,
            _ => 0,
        };
        self.table.carry(from, to, count);
        let turned = self.table.pile_mut(from).turn_top_up();
        self.add_score(delta + if turned { 5 } else { 0 });
        Effect::Carried { turned, runs_off: Vec::new() }
    }

    fn stock(&mut self) -> Effect {
        let drawn = self.options.draw.cards().min(self.table.pile(STOCK).len());
        if drawn > 0 {
            for _ in 0..drawn {
                self.flip_over(STOCK, WASTE, true);
            }
            return Effect::Stocked { moved: drawn as u8, runs_off: Vec::new() };
        }
        let waste = self.table.pile(WASTE).len();
        for _ in 0..waste {
            self.flip_over(WASTE, STOCK, false);
        }
        self.add_score(if self.options.draw == Draw::One { -100 } else { -20 });
        // The waste is at most the 24 cards of the stock.
        Effect::Stocked { moved: waste as u8, runs_off: Vec::new() }
    }

    /// Moves the top card of `from` to `to` facing `up`.
    fn flip_over(&mut self, from: PileId, to: PileId, up: bool) {
        if let Some(slot) = self.table.pile_mut(from).pop() {
            self.table.pile_mut(to).push(slot.card, up);
        }
    }
}

fn column_id(number: usize) -> PileId {
    PileId::new(PileKind::Column, number as u8)
}

/// The foundation that takes the suit of `card`.
fn foundation_id(card: Card) -> PileId {
    PileId::new(PileKind::Foundation, card.suit.index() as u8)
}

impl Rules for Klondike {
    fn table(&self) -> &Table {
        &self.table
    }

    fn allows(&self, mv: Move) -> bool {
        match mv {
            Move::Stock => !self.table.pile(STOCK).is_empty() || !self.table.pile(WASTE).is_empty(),
            Move::Pair { .. } => false,
            Move::Carry { from, to, count } => self.carry_allowed(from, to, usize::from(count)),
        }
    }

    fn legal_moves(&self) -> Vec<Move> {
        let mut moves = Vec::new();
        if self.allows(Move::Stock) {
            moves.push(Move::Stock);
        }
        let sources = self
            .table
            .of(PileKind::Waste)
            .iter()
            .chain(self.table.of(PileKind::Column))
            .chain(self.table.of(PileKind::Foundation));
        for source in sources {
            let most = if source.id().kind == PileKind::Column { source.up_count() } else { 1 };
            let targets =
                self.table.of(PileKind::Foundation).iter().chain(self.table.of(PileKind::Column));
            for target in targets {
                for count in 1..=most.min(source.len()) {
                    let mv = Move::Carry { from: source.id(), to: target.id(), count: count as u8 };
                    if self.allows(mv) {
                        moves.push(mv);
                    }
                }
            }
        }
        moves
    }

    fn perform(&mut self, mv: Move) -> Done {
        let score_before = self.score;
        let effect = match mv {
            Move::Carry { from, to, count } => self.carry(from, to, usize::from(count)),
            Move::Stock => self.stock(),
            Move::Pair { .. } => unreachable!("Klondike has no Pair move"),
        };
        self.moves += 1;
        Done { mv, score_before, effect }
    }

    fn undo(&mut self, done: &Done) {
        match (&done.mv, &done.effect) {
            (&Move::Carry { from, to, count }, &Effect::Carried { turned, .. }) => {
                if turned {
                    self.table.pile_mut(from).turn_top_down();
                }
                self.table.carry(to, from, usize::from(count));
            }
            (Move::Stock, &Effect::Stocked { moved, .. }) => {
                // A draw leaves at least one card on the waste, and a
                // recycle leaves it empty.
                let recycled = self.table.pile(WASTE).is_empty();
                for _ in 0..moved {
                    if recycled {
                        self.flip_over(STOCK, WASTE, true);
                    } else {
                        self.flip_over(WASTE, STOCK, false);
                    }
                }
            }
            _ => unreachable!("a Klondike move has the effect Klondike gives it"),
        }
        self.score = done.score_before;
        self.moves -= 1;
    }

    fn is_won(&self) -> bool {
        self.table.of(PileKind::Foundation).iter().map(Pile::len).sum::<usize>() == 52
    }

    fn status(&self) -> Status {
        if self.is_won() {
            return Status::Won;
        }
        let stuck = self.legal_moves().iter().all(|mv| *mv == Move::Stock)
            && !self
                .table
                .of(PileKind::Stock)
                .iter()
                .chain(self.table.of(PileKind::Waste))
                .flat_map(Pile::cards)
                .any(|slot: &Slot| self.lands_somewhere(slot.card));
        if stuck { Status::Lost } else { Status::Playing }
    }

    fn score(&self) -> Option<i32> {
        (self.options.scoring == Scoring::Standard).then_some(self.score)
    }

    fn moves_made(&self) -> u32 {
        self.moves
    }

    fn key(&self) -> u128 {
        if self.options.draw == Draw::Three {
            return self.table.key(&[PileKind::Column], &[], 0);
        }
        // With one card drawn at a time every card of the stock and waste
        // can be brought to the top by turning, so the two piles are one
        // ring of cards and only the ring's order matters, not where it is
        // turned to.
        let ring = self.ring();
        let first = (0..ring.len()).min_by_key(|&place| ring[place]).unwrap_or(0);
        let ring_hash = (0..ring.len()).fold(ring.len() as u64, |hash, step| {
            hash.wrapping_mul(0x100_0000_01B3) ^ ring[(first + step) % ring.len()]
        });
        self.table.key(&[PileKind::Column], &[PileKind::Stock, PileKind::Waste], ring_hash)
    }

    fn search_moves(&self) -> Vec<Vec<Move>> {
        let mut lines: Vec<Vec<Move>> = self
            .legal_moves()
            .into_iter()
            .filter(|&mv| mv != Move::Stock)
            .map(|mv| vec![mv])
            .collect();
        // Turning the stock changes nothing but which card of the stock
        // and waste is on top, so a line is a run of turns that ends by
        // playing the card that comes up.
        let mut probe = self.clone();
        let mut turns = Vec::new();
        let mut reached = HashSet::new();
        while turns.len() < MOST_TURNS && probe.allows(Move::Stock) {
            probe.perform(Move::Stock);
            turns.push(Move::Stock);
            if probe.table.pile(STOCK) == self.table.pile(STOCK)
                && probe.table.pile(WASTE) == self.table.pile(WASTE)
            {
                break;
            }
            let Some(top) = probe.table.pile(WASTE).top() else {
                continue;
            };
            for target in
                probe.table.of(PileKind::Foundation).iter().chain(probe.table.of(PileKind::Column))
            {
                let play = Move::Carry { from: WASTE, to: target.id(), count: 1 };
                if probe.allows(play) && reached.insert((top.card, target.id())) {
                    let mut line = turns.clone();
                    line.push(play);
                    lines.push(line);
                }
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::Suit;
    use crate::rules::History;
    use crate::testing::{card, column, random_plays_undo_and_redo, run_to, table};

    const STANDARD: Options = Options { draw: Draw::One, scoring: Scoring::Standard };
    const THREE: Options = Options { draw: Draw::Three, scoring: Scoring::Standard };
    const UNSCORED: Options = Options { draw: Draw::One, scoring: Scoring::None };
    const NO_FOUNDATIONS: [&str; 4] = ["", "", "", ""];

    fn carry(from: PileId, to: PileId, count: u8) -> Move {
        Move::Carry { from, to, count }
    }

    fn foundation(number: u8) -> PileId {
        PileId::new(PileKind::Foundation, number)
    }

    /// A position from the stock, the waste, the four foundations (spades,
    /// hearts, diamonds, clubs) and the columns, each bottom first.
    fn position(
        stock: &str,
        waste: &str,
        foundations: [&str; 4],
        columns: &[&str],
        options: Options,
    ) -> Klondike {
        let mut spec = vec![(PileKind::Stock, stock), (PileKind::Waste, waste)];
        spec.extend(foundations.iter().map(|cards| (PileKind::Foundation, *cards)));
        spec.extend(columns.iter().map(|cards| (PileKind::Column, *cards)));
        Klondike::from_table(table(&spec), options)
    }

    fn open(columns: &[&str]) -> Klondike {
        position("", "", NO_FOUNDATIONS, columns, STANDARD)
    }

    #[test]
    fn a_deal_has_the_columns_stock_and_faces_of_the_rules() {
        let game = Klondike::new(5, STANDARD);
        let t = game.table();
        for (number, column) in t.of(PileKind::Column).iter().enumerate() {
            assert_eq!(column.len(), number + 1);
            assert_eq!(column.up_count(), 1);
            assert!(column.top().is_some_and(|slot| slot.up));
        }
        assert_eq!(t.pile(STOCK).len(), 24);
        assert!(t.pile(STOCK).cards().iter().all(|slot| !slot.up));
        assert_eq!(t.card_count(), 52);
        assert_eq!(game.status(), Status::Playing);
    }

    #[test]
    fn a_seed_gives_the_same_deal() {
        let first = Klondike::new(77, STANDARD);
        assert_eq!(first.table(), Klondike::new(77, STANDARD).table());
        assert_ne!(first.table(), Klondike::new(78, STANDARD).table());
    }

    #[test]
    fn a_card_goes_on_the_next_rank_up_of_the_other_color() {
        let game = open(&["9H 8C", "9S 8D", "7C", "9H 8H"]);
        assert!(!game.allows(carry(column(0), column(1), 1)));
        assert!(!game.allows(carry(column(2), column(0), 1)));
        assert!(game.allows(carry(column(2), column(1), 1)));
        assert!(game.allows(carry(column(2), column(3), 1)));
        assert!(!game.allows(carry(column(1), column(2), 1)));
    }

    #[test]
    fn only_a_king_goes_to_an_empty_column() {
        let game = position("", "KH", NO_FOUNDATIONS, &["", "QS", "KC"], STANDARD);
        assert!(game.allows(carry(WASTE, column(0), 1)));
        assert!(game.allows(carry(column(2), column(0), 1)));
        assert!(!game.allows(carry(column(1), column(0), 1)));
    }

    #[test]
    fn a_run_moves_together_but_never_a_face_down_card() {
        let game = open(&["~5S 9H 8S 7D", "TS", "~2C"]);
        assert!(game.allows(carry(column(0), column(1), 3)));
        assert!(!game.allows(carry(column(0), column(1), 2)));
        assert!(!game.allows(carry(column(0), column(1), 4)));
        assert!(!game.allows(carry(column(0), column(1), 0)));
        assert!(!game.allows(carry(column(2), column(1), 1)));
    }

    #[test]
    fn a_foundation_takes_its_suit_in_order_and_one_card_at_a_time() {
        let mut game = open(&["2H AH", "AS", "2S", "3H 2C"]);
        assert!(game.allows(carry(column(0), foundation(1), 1)));
        assert!(!game.allows(carry(column(0), foundation(0), 1)));
        assert!(game.allows(carry(column(1), foundation(0), 1)));
        assert!(!game.allows(carry(column(2), foundation(0), 1)));
        assert!(!game.allows(carry(column(3), foundation(1), 2)));
        game.play(carry(column(1), foundation(0), 1)).unwrap();
        assert!(game.allows(carry(column(2), foundation(0), 1)));
    }

    #[test]
    fn a_card_comes_back_from_a_foundation_to_a_column_that_takes_it() {
        let game = position("", "", ["", "AH 2H 3H", "", ""], &["4H", "4D", "5H"], STANDARD);
        assert!(!game.allows(carry(foundation(1), column(0), 1)));
        let game = position("", "", ["", "AH 2H 3H 4H", "", ""], &["5S", "6C", "5H"], STANDARD);
        assert!(game.allows(carry(foundation(1), column(0), 1)));
        assert!(!game.allows(carry(foundation(1), column(1), 1)));
        assert!(!game.allows(carry(foundation(1), foundation(0), 1)));
        assert!(!game.allows(carry(foundation(0), column(0), 1)));
    }

    #[test]
    fn piles_that_do_not_exist_and_wrong_sources_are_refused() {
        let game = position("~3S", "", NO_FOUNDATIONS, &["8H"], STANDARD);
        assert!(!game.allows(carry(column(0), column(5), 1)));
        assert!(!game.allows(carry(column(9), column(0), 1)));
        assert!(!game.allows(carry(STOCK, column(0), 1)));
        assert!(!game.allows(carry(column(0), column(0), 1)));
        assert!(!game.allows(Move::Pair { a: column(0), b: column(1) }));
    }

    #[test]
    fn the_waste_gives_only_its_top_card() {
        let game = position("", "7S 7D", NO_FOUNDATIONS, &["8C", "8H"], STANDARD);
        assert!(game.allows(carry(WASTE, column(0), 1)));
        assert!(!game.allows(carry(WASTE, column(0), 2)));
        assert!(!game.allows(carry(WASTE, column(1), 1)));
        assert_eq!(game.legal_moves(), [Move::Stock, carry(WASTE, column(0), 1)]);
    }

    #[test]
    fn draw_one_turns_one_card_and_draw_three_shows_three() {
        let mut one = position("~2S ~3S ~4S ~5S", "", NO_FOUNDATIONS, &["KC"], STANDARD);
        one.play(Move::Stock).unwrap();
        let waste = one.table().pile(WASTE);
        assert_eq!(waste.len(), 1);
        assert_eq!(waste.top(), Some(Slot { card: card("5S"), up: true }));

        let mut three = position("~2S ~3S ~4S ~5S", "", NO_FOUNDATIONS, &["KC"], THREE);
        three.play(Move::Stock).unwrap();
        let waste = three.table().pile(WASTE);
        assert_eq!(waste.len(), 3);
        assert!(waste.cards().iter().all(|slot| slot.up));
        assert_eq!(waste.top().map(|slot| slot.card), Some(card("3S")));
        three.play(Move::Stock).unwrap();
        assert_eq!(three.table().pile(WASTE).len(), 4);
        assert!(three.table().pile(STOCK).is_empty());
    }

    #[test]
    fn going_through_the_stock_again_costs_and_restores_the_order() {
        let mut game = position("~2S ~3S", "", NO_FOUNDATIONS, &["KC"], STANDARD);
        game.score = 150;
        let stock = game.table().pile(STOCK).clone();
        game.play(Move::Stock).unwrap();
        game.play(Move::Stock).unwrap();
        assert!(game.table().pile(STOCK).is_empty());
        assert_eq!(game.score(), Some(150));
        game.play(Move::Stock).unwrap();
        assert_eq!(game.score(), Some(50));
        assert_eq!(game.table().pile(STOCK), &stock);
        assert!(game.table().pile(WASTE).is_empty());
    }

    #[test]
    fn going_through_in_draw_three_costs_twenty_and_never_below_zero() {
        let mut game = position("~2S", "", NO_FOUNDATIONS, &["KC"], THREE);
        game.score = 70;
        game.play(Move::Stock).unwrap();
        game.play(Move::Stock).unwrap();
        assert_eq!(game.score(), Some(50));
        game.play(Move::Stock).unwrap();
        game.play(Move::Stock).unwrap();
        game.play(Move::Stock).unwrap();
        game.play(Move::Stock).unwrap();
        assert_eq!(game.score(), Some(10));
        game.play(Move::Stock).unwrap();
        game.play(Move::Stock).unwrap();
        assert_eq!(game.score(), Some(0));
    }

    #[test]
    fn the_stock_cannot_turn_when_it_and_the_waste_are_empty() {
        let mut game = open(&["KC"]);
        assert!(!game.allows(Move::Stock));
        assert!(game.play(Move::Stock).is_err());
        assert_eq!(game.moves_made(), 0);
    }

    #[test]
    fn the_standard_score_follows_the_rules() {
        let mut game = position("", "7H", NO_FOUNDATIONS, &["~2D 8S", "9D"], STANDARD);
        game.play(carry(WASTE, column(0), 1)).unwrap();
        assert_eq!(game.score(), Some(5));
        game.play(carry(column(0), column(1), 2)).unwrap();
        assert_eq!(game.score(), Some(10));

        let mut game = position("", "", ["AS", "", "", ""], &["~AH 2S", "3D"], STANDARD);
        game.play(carry(column(0), foundation(0), 1)).unwrap();
        assert_eq!(game.score(), Some(15));
        game.play(carry(column(0), foundation(1), 1)).unwrap();
        assert_eq!(game.score(), Some(25));
    }

    #[test]
    fn a_card_taken_back_from_a_foundation_costs_fifteen_but_not_below_zero() {
        let mut game = position("", "", ["", "AH 2H 3H 4H", "", ""], &["5S", "6C"], STANDARD);
        game.score = 20;
        game.play(carry(foundation(1), column(0), 1)).unwrap();
        assert_eq!(game.score(), Some(5));
        game.play(carry(column(0), column(1), 2)).unwrap_err();
        let mut game = position("", "", ["", "AH 2H 3H 4H", "", ""], &["5S"], STANDARD);
        game.play(carry(foundation(1), column(0), 1)).unwrap();
        assert_eq!(game.score(), Some(0));
    }

    #[test]
    fn scoring_none_keeps_no_score() {
        let mut game = position("", "7H", NO_FOUNDATIONS, &["8S"], UNSCORED);
        game.play(carry(WASTE, column(0), 1)).unwrap();
        assert_eq!(game.score(), None);
    }

    #[test]
    fn moving_the_last_face_up_card_turns_the_next_and_undo_turns_it_back() {
        let mut game = open(&["~KC ~7S 6H", "7C"]);
        let before = game.table().clone();
        let done = game.play(carry(column(0), column(1), 1)).unwrap();
        assert_eq!(done.effect, Effect::Carried { turned: true, runs_off: Vec::new() });
        assert!(game.table().pile(column(0)).top().is_some_and(|slot| slot.up));
        assert_eq!(game.score(), Some(5));
        game.undo(&done);
        assert_eq!(game.table(), &before);
        assert_eq!(game.moves_made(), 0);
        assert_eq!(game.score(), Some(0));
    }

    #[test]
    fn a_game_with_every_card_home_is_won() {
        let all: Vec<String> = Suit::ALL
            .iter()
            .map(|suit| {
                let letter = ["S", "H", "D", "C"][suit.index()];
                ["A", "2", "3", "4", "5", "6", "7", "8", "9", "T", "J", "Q", "K"]
                    .map(|rank| format!("{rank}{letter}"))
                    .join(" ")
            })
            .collect();
        let game = position("", "", [&all[0], &all[1], &all[2], &all[3]], &[], STANDARD);
        assert_eq!(game.status(), Status::Won);
        assert!(game.is_won());
    }

    #[test]
    fn a_game_with_nothing_playable_is_lost_and_one_with_a_card_to_find_is_not() {
        let stuck = position("~5D", "9H", NO_FOUNDATIONS, &["2C", "3C"], STANDARD);
        assert_eq!(stuck.status(), Status::Lost);
        let open = position("~5D ~6H", "9H", NO_FOUNDATIONS, &["2C", "7C"], STANDARD);
        assert_eq!(open.status(), Status::Playing);
    }

    #[test]
    fn foundation_moves_list_the_cards_that_can_go_home() {
        let game = position("", "AD", NO_FOUNDATIONS, &["AS 3C", "2H AH"], STANDARD);
        let moves = game.foundation_moves();
        assert_eq!(moves.len(), 2);
        assert!(moves.contains(&carry(WASTE, foundation(2), 1)));
        assert!(moves.contains(&carry(column(1), foundation(1), 1)));
        assert!(!moves.contains(&carry(column(0), foundation(0), 1)));
    }

    #[test]
    fn the_rest_goes_up_by_itself_once_every_card_is_face_up() {
        let foundations = [run_to('S', 11), run_to('H', 11), run_to('D', 13), run_to('C', 13)];
        let game = position(
            "",
            "",
            [&foundations[0], &foundations[1], &foundations[2], &foundations[3]],
            &["KS QS", "KH QH"],
            STANDARD,
        );
        let line = game.finishing_moves();
        assert_eq!(line.len(), 4);
        let mut played = game.clone();
        for mv in line {
            played.play(mv).unwrap();
        }
        assert_eq!(played.status(), Status::Won);
    }

    #[test]
    fn nothing_finishes_by_itself_while_the_stock_holds_cards() {
        let foundations = [run_to('S', 12), run_to('H', 13), run_to('D', 13), run_to('C', 13)];
        let game = position(
            "~KS",
            "",
            [&foundations[0], &foundations[1], &foundations[2], &foundations[3]],
            &[],
            STANDARD,
        );
        assert!(game.finishing_moves().is_empty());
    }

    #[test]
    fn a_game_with_a_hidden_card_has_no_finishing_moves() {
        let game = position("", "", NO_FOUNDATIONS, &["~AS", "AH"], STANDARD);
        assert!(game.finishing_moves().is_empty());
    }

    #[test]
    fn a_search_line_turns_the_stock_until_the_card_wanted_comes_up() {
        let game = position("~6D ~7S", "", NO_FOUNDATIONS, &["8H"], STANDARD);
        let lines = game.search_moves();
        let play = carry(WASTE, column(0), 1);
        assert!(lines.contains(&vec![Move::Stock, play]));
        assert!(!lines.contains(&vec![Move::Stock, Move::Stock, play]));
        assert!(lines.iter().all(|line| line.last() != Some(&Move::Stock)));
    }

    #[test]
    fn with_one_card_drawn_the_stock_and_waste_are_one_ring_for_the_key() {
        let turned = position("~6D", "7S", NO_FOUNDATIONS, &["8H"], STANDARD);
        let waiting = position("~6D ~7S", "", NO_FOUNDATIONS, &["8H"], STANDARD);
        let other = position("~7S ~6D", "", NO_FOUNDATIONS, &["8H"], STANDARD);
        assert_eq!(turned.key(), waiting.key());
        assert_eq!(waiting.key(), other.key());
        let three = |game: &Klondike| Klondike::from_table(game.table().clone(), THREE).key();
        assert_ne!(three(&turned), three(&waiting));
    }

    #[test]
    fn thousands_of_random_plays_undo_and_redo_exactly() {
        for options in [STANDARD, THREE, UNSCORED] {
            random_plays_undo_and_redo(|seed| Klondike::new(seed, options), 300, 120);
        }
    }

    #[test]
    fn history_redoes_what_it_undid_until_a_new_move() {
        let mut game = position("~2S ~3S", "", NO_FOUNDATIONS, &["KC"], STANDARD);
        let mut history = History::new();
        history.play(&mut game, Move::Stock).unwrap();
        history.play(&mut game, Move::Stock).unwrap();
        assert_eq!(history.undo(&mut game), Some(Move::Stock));
        assert!(history.can_redo());
        history.play(&mut game, Move::Stock).unwrap();
        assert!(!history.can_redo());
        assert_eq!(game.moves_made(), 2);
    }
}
