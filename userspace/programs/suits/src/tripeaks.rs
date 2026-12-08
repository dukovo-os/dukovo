// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! TriPeaks: three peaks of cards, a stock and a waste.
//!
//! The 28 cards of the peaks lie in four rows of 3, 6, 9 and 10 places,
//! numbered row by row from the left. Each place is a pile of its own
//! ([`PileKind::Column`] 0 to 27) holding one card or none. A card of the
//! upper three rows is covered by the two cards of the row below that
//! overlap it ([`COVERED_BY`]); the bottom row is covered by nothing. The
//! bottom row lies face up and a card turns face up when nothing covers it
//! any more, so a card is face up exactly when it is free. Of the 24 other
//! cards one lies face up on the waste and 23 are in the stock.
//!
//! A free card goes to the waste when its rank is one above or one below
//! the waste's top card; with the wrap option king and ace are neighbors
//! too. The stock turns one card at a time onto the waste and is never put
//! back. The game is won when the peaks are gone and lost when the stock
//! is empty and no free card fits the waste.
//!
//! Each card played from the peaks scores the length of the run of plays
//! since the last turn of the stock (1, then 2, then 3, and so on), the
//! top card of a peak adds 15 and the last of the three peaks adds 30 more.
//! A turn of the stock ends the run. The run is part of the game's state,
//! so [`Rules::undo`] restores it with the score.

use crate::cards::{Card, Rank, shuffle, standard_deck};
use crate::rules::{Done, Effect, Move, PileId, PileKind, Rules, Status, Table};

const STOCK: PileId = PileId::new(PileKind::Stock, 0);
const WASTE: PileId = PileId::new(PileKind::Waste, 0);
/// The places of the peaks.
pub const PLACES: usize = 28;
/// The number of peaks, whose top cards are places 0 to 2.
pub const PEAKS: usize = 3;
/// Where each row ends, as a place number.
const ROW_ENDS: [usize; 4] = [3, 9, 18, 28];
/// What clearing a peak adds to the score, and what clearing the third
/// adds on top of that.
const PEAK_BONUS: i32 = 15;
const ALL_PEAKS_BONUS: i32 = 30;

/// The two places that cover each place of the three upper rows. A place
/// of the bottom row has no entry: nothing covers it.
const COVERED_BY: [[u8; 2]; 18] = [
    [3, 4],
    [5, 6],
    [7, 8],
    [9, 10],
    [10, 11],
    [12, 13],
    [13, 14],
    [15, 16],
    [16, 17],
    [18, 19],
    [19, 20],
    [20, 21],
    [21, 22],
    [22, 23],
    [23, 24],
    [24, 25],
    [25, 26],
    [26, 27],
];

/// The choices of a TriPeaks game.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Options {
    /// Whether king and ace are neighbors.
    pub wrap: bool,
}

/// A game of TriPeaks.
#[derive(Clone, Debug)]
pub struct TriPeaks {
    table: Table,
    options: Options,
    score: i32,
    run: u32,
    moves: u32,
}

/// The pile of place `index`.
fn place_id(index: usize) -> PileId {
    // A place number is below 28.
    PileId::new(PileKind::Column, index as u8)
}

/// The row of place `index` and where its middle lies across the table,
/// in widths of a card of the bottom row, whose places have the middles 0
/// to 9. The drawing and the menu's picture both stand the cards by it.
#[must_use]
pub fn spot(index: usize) -> (usize, f32) {
    let row = ROW_ENDS.iter().position(|&end| index < end).unwrap_or(ROW_ENDS.len() - 1);
    let first = if row == 0 { 0 } else { ROW_ENDS[row - 1] };
    let at = index - first;
    let across = match row {
        0 => 3.0 * at as f32 + 1.5,
        1 => 3.0 * (at / 2) as f32 + 1.0 + (at % 2) as f32,
        2 => at as f32 + 0.5,
        _ => at as f32,
    };
    (row, across)
}

/// The places that cover place `index`.
fn covering(index: usize) -> &'static [u8] {
    COVERED_BY.get(index).map_or(&[], |pair| pair.as_slice())
}

/// The places whose cards place `index` covers.
fn covered(index: usize) -> impl Iterator<Item = usize> {
    (0..COVERED_BY.len()).filter(move |&place| COVERED_BY[place].contains(&(index as u8)))
}

/// Whether place `index` of `table` holds a card that nothing covers.
fn is_free(table: &Table, index: usize) -> bool {
    !table.pile(place_id(index)).is_empty()
        && covering(index).iter().all(|&over| table.pile(place_id(usize::from(over))).is_empty())
}

/// The places of `table` whose cards are free, row by row from the left.
#[must_use]
pub fn free_places(table: &Table) -> Vec<PileId> {
    (0..PLACES).filter(|&index| is_free(table, index)).map(place_id).collect()
}

impl TriPeaks {
    /// The game that `seed` deals: the shuffled deck's first 28 cards go to
    /// the peaks, row by row, the next card face up to the waste and the
    /// other 23 to the stock.
    #[must_use]
    pub fn new(seed: u64, options: Options) -> TriPeaks {
        let mut deck = standard_deck();
        shuffle(&mut deck, seed);
        let mut table = Table::new([1, 1, 0, 0, PLACES]);
        let mut rest = deck.split_off(PLACES);
        for (index, card) in deck.into_iter().enumerate() {
            table.pile_mut(place_id(index)).push(card, index >= ROW_ENDS[2]);
        }
        if let Some(card) = rest.pop() {
            table.pile_mut(WASTE).push(card, true);
        }
        for card in rest {
            table.pile_mut(STOCK).push(card, false);
        }
        TriPeaks { table, options, score: 0, run: 0, moves: 0 }
    }

    /// A game on a hand-made table.
    #[cfg(test)]
    pub(crate) fn from_table(table: Table, options: Options) -> TriPeaks {
        TriPeaks { table, options, score: 0, run: 0, moves: 0 }
    }

    /// The choices the game was dealt with.
    #[must_use]
    pub fn options(&self) -> Options {
        self.options
    }

    /// How many plays from the peaks in a row there have been since the
    /// stock was last turned.
    #[must_use]
    pub fn run(&self) -> u32 {
        self.run
    }

    /// How many cards are left on the peaks.
    #[must_use]
    pub fn cards_left(&self) -> usize {
        (0..PLACES).filter(|&index| !self.table.pile(place_id(index)).is_empty()).count()
    }

    /// How many of the three peaks have lost their top card.
    #[must_use]
    pub fn peaks_cleared(&self) -> usize {
        (0..PEAKS).filter(|&index| self.table.pile(place_id(index)).is_empty()).count()
    }

    /// The card on top of the waste, if there is one.
    #[must_use]
    pub fn waste_top(&self) -> Option<Card> {
        self.table.pile(WASTE).top().map(|slot| slot.card)
    }

    /// Whether a card of rank `a` is one above or one below rank `b`.
    fn neighbors(&self, a: Rank, b: Rank) -> bool {
        let apart = a.number().abs_diff(b.number());
        apart == 1 || (self.options.wrap && apart == 12)
    }

    /// Whether the card of place `from` may go to the waste now.
    #[must_use]
    pub fn fits_waste(&self, from: PileId) -> bool {
        let index = usize::from(from.number);
        if from.kind != PileKind::Column || index >= PLACES || !is_free(&self.table, index) {
            return false;
        }
        let (Some(slot), Some(top)) = (self.table.pile(from).top(), self.waste_top()) else {
            return false;
        };
        self.neighbors(slot.card.rank, top.rank)
    }

    /// Plays the card of place `from` to the waste.
    fn play_card(&mut self, from: PileId) -> Effect {
        let run_before = self.run;
        self.table.carry(from, WASTE, 1);
        let index = usize::from(from.number);
        for under in covered(index) {
            if is_free(&self.table, under) {
                self.table.pile_mut(place_id(under)).turn_top_up();
            }
        }
        self.run += 1;
        // A run is at most the 28 cards of the peaks.
        self.score += self.run as i32;
        if index < PEAKS {
            self.score += PEAK_BONUS;
            if self.peaks_cleared() == PEAKS {
                self.score += ALL_PEAKS_BONUS;
            }
        }
        Effect::Peaks { run_before }
    }

    /// Turns the top card of the stock onto the waste.
    fn turn_stock(&mut self) -> Effect {
        let run_before = self.run;
        if let Some(slot) = self.table.pile_mut(STOCK).pop() {
            self.table.pile_mut(WASTE).push(slot.card, true);
        }
        self.run = 0;
        Effect::Peaks { run_before }
    }
}

impl Rules for TriPeaks {
    fn table(&self) -> &Table {
        &self.table
    }

    fn allows(&self, mv: Move) -> bool {
        match mv {
            Move::Stock => !self.table.pile(STOCK).is_empty(),
            Move::Carry { from, to, count } => to == WASTE && count == 1 && self.fits_waste(from),
            Move::Pair { .. } => false,
        }
    }

    fn legal_moves(&self) -> Vec<Move> {
        let mut moves = Vec::new();
        if self.allows(Move::Stock) {
            moves.push(Move::Stock);
        }
        for from in free_places(&self.table) {
            if self.fits_waste(from) {
                moves.push(Move::Carry { from, to: WASTE, count: 1 });
            }
        }
        moves
    }

    fn perform(&mut self, mv: Move) -> Done {
        let score_before = self.score;
        let effect = match mv {
            Move::Carry { from, .. } => self.play_card(from),
            Move::Stock => self.turn_stock(),
            Move::Pair { .. } => unreachable!("TriPeaks has no Pair move"),
        };
        self.moves += 1;
        Done { mv, score_before, effect }
    }

    fn undo(&mut self, done: &Done) {
        let Effect::Peaks { run_before } = done.effect else {
            unreachable!("a TriPeaks move has the effect TriPeaks gives it");
        };
        match done.mv {
            Move::Carry { from, .. } => {
                self.table.carry(WASTE, from, 1);
                // The cards this card covers were covered before the play,
                // and so were face down.
                for under in covered(usize::from(from.number)) {
                    self.table.pile_mut(place_id(under)).turn_top_down();
                }
            }
            Move::Stock => {
                if let Some(slot) = self.table.pile_mut(WASTE).pop() {
                    self.table.pile_mut(STOCK).push(slot.card, false);
                }
            }
            Move::Pair { .. } => unreachable!("TriPeaks has no Pair move"),
        }
        self.run = run_before;
        self.score = done.score_before;
        self.moves -= 1;
    }

    fn is_won(&self) -> bool {
        self.cards_left() == 0
    }

    fn status(&self) -> Status {
        if self.is_won() {
            Status::Won
        } else if self.legal_moves().is_empty() {
            Status::Lost
        } else {
            Status::Playing
        }
    }

    fn score(&self) -> Option<i32> {
        Some(self.score)
    }

    fn moves_made(&self) -> u32 {
        self.moves
    }

    fn key(&self) -> u128 {
        self.table.key(&[], &[], 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::History;
    use crate::testing::{card, card_ids, random_plays_undo_and_redo, table};

    const WRAP: Options = Options { wrap: true };
    const PLAIN: Options = Options { wrap: false };

    /// A position from the stock, the waste and the peaks' places given as
    /// (place, cards) pairs; the other places are empty.
    fn position(stock: &str, waste: &str, places: &[(usize, &str)], options: Options) -> TriPeaks {
        let mut spec = vec![(PileKind::Stock, stock), (PileKind::Waste, waste)];
        for index in 0..PLACES {
            let cards = places.iter().find(|(at, _)| *at == index).map_or("", |(_, cards)| *cards);
            spec.push((PileKind::Column, cards));
        }
        TriPeaks::from_table(table(&spec), options)
    }

    fn play_from(index: usize) -> Move {
        Move::Carry { from: place_id(index), to: WASTE, count: 1 }
    }

    #[test]
    fn a_deal_has_three_peaks_a_bottom_row_face_up_a_waste_card_and_23_in_the_stock() {
        let game = TriPeaks::new(4, WRAP);
        let table = game.table();
        assert_eq!(table.of(PileKind::Column).len(), PLACES);
        for index in 0..PLACES {
            let pile = table.pile(place_id(index));
            assert_eq!(pile.len(), 1);
            assert_eq!(pile.up_count(), usize::from(index >= 18), "place {index}");
        }
        assert_eq!(table.pile(STOCK).len(), 23);
        assert_eq!(table.pile(STOCK).up_count(), 0);
        assert_eq!(table.pile(WASTE).len(), 1);
        assert_eq!(table.pile(WASTE).up_count(), 1);
        assert_eq!(card_ids(table).len(), 52);
        assert_eq!(game.score(), Some(0));
        assert_eq!(game.status(), Status::Playing);
        assert_eq!(free_places(table).len(), 10);
    }

    #[test]
    fn a_seed_gives_the_same_deal() {
        assert_eq!(TriPeaks::new(9, WRAP).table(), TriPeaks::new(9, WRAP).table());
        assert_ne!(TriPeaks::new(9, WRAP).table(), TriPeaks::new(10, WRAP).table());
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
    }

    #[test]
    fn the_rows_hold_3_6_9_and_10_cards_and_the_bottom_row_ten_places_wide() {
        let rows: Vec<usize> =
            (0..4).map(|row| (0..PLACES).filter(|&index| spot(index).0 == row).count()).collect();
        assert_eq!(rows, [3, 6, 9, 10]);
        assert_eq!(spot(18), (3, 0.0));
        assert_eq!(spot(27), (3, 9.0));
        assert_eq!(spot(1), (0, 4.5));
    }

    #[test]
    fn a_free_card_one_above_or_below_the_waste_goes_to_it_and_no_other() {
        let game = position(
            "~2S",
            "7H",
            &[(18, "6S"), (19, "8C"), (20, "9D"), (21, "7S"), (22, "AH")],
            WRAP,
        );
        assert!(game.allows(play_from(18)));
        assert!(game.allows(play_from(19)));
        assert!(!game.allows(play_from(20)));
        assert!(!game.allows(play_from(21)), "the same rank is not a neighbor");
        assert!(!game.allows(play_from(22)));
        assert!(!game.allows(play_from(23)), "an empty place has no card");
        assert_eq!(game.legal_moves(), [Move::Stock, play_from(18), play_from(19)]);
    }

    #[test]
    fn a_covered_card_does_not_move_even_when_it_fits() {
        let game = position("", "7H", &[(9, "~6S"), (18, "KS"), (19, "2D")], WRAP);
        assert!(!game.allows(play_from(9)));
        assert!(game.legal_moves().is_empty());
    }

    #[test]
    fn king_and_ace_are_neighbors_only_with_the_wrap_option() {
        let on_king = position("", "KH", &[(18, "AS")], WRAP);
        assert!(on_king.allows(play_from(18)));
        let on_ace = position("", "AS", &[(18, "KH")], WRAP);
        assert!(on_ace.allows(play_from(18)));
        let flat_king = position("", "KH", &[(18, "AS")], PLAIN);
        assert!(!flat_king.allows(play_from(18)));
        let flat_ace = position("", "AS", &[(18, "KH"), (19, "2S")], PLAIN);
        assert!(!flat_ace.allows(play_from(18)));
        assert!(flat_ace.allows(play_from(19)));
        let queen = position("", "KH", &[(18, "QS")], PLAIN);
        assert!(queen.allows(play_from(18)));
    }

    #[test]
    fn only_the_play_to_the_waste_is_a_move() {
        let game = position("~2S", "7H", &[(18, "6S")], WRAP);
        let to = |from: PileId, to: PileId, count| Move::Carry { from, to, count };
        assert!(!game.allows(to(place_id(18), place_id(19), 1)));
        assert!(!game.allows(to(place_id(18), WASTE, 2)));
        assert!(!game.allows(to(WASTE, place_id(18), 1)));
        assert!(!game.allows(to(STOCK, WASTE, 1)));
        assert!(!game.allows(to(PileId::new(PileKind::Column, 40), WASTE, 1)));
        assert!(!game.allows(Move::Pair { a: place_id(18), b: place_id(19) }));
        assert!(game.foundation_moves().is_empty());
        assert!(game.finishing_moves().is_empty());
    }

    #[test]
    fn playing_a_card_turns_up_the_cards_it_uncovers_and_undo_turns_them_down_again() {
        let mut game = position(
            "~2S",
            "7H",
            &[(9, "~3C"), (10, "~4C"), (18, "6S"), (19, "5H"), (20, "KS")],
            WRAP,
        );
        let start = game.table().clone();
        let first = game.play(play_from(18)).unwrap();
        assert!(!game.table().pile(place_id(9)).cards()[0].up, "place 19 still covers it");
        let second = game.play(play_from(19)).unwrap();
        assert!(game.table().pile(place_id(9)).cards()[0].up, "nothing covers it now");
        assert!(!game.table().pile(place_id(10)).cards()[0].up, "place 20 still covers it");
        assert_eq!(game.table().pile(WASTE).len(), 3);
        assert_eq!(game.table().pile(WASTE).top().unwrap().card, card("5H"));
        game.undo(&second);
        assert!(!game.table().pile(place_id(9)).cards()[0].up);
        game.undo(&first);
        assert_eq!(game.table(), &start);
        assert_eq!(game.moves_made(), 0);
    }

    #[test]
    fn the_stock_turns_one_card_onto_the_waste_and_is_never_put_back() {
        let mut game = position("~2S ~3S", "7H", &[(18, "KS")], WRAP);
        let start = game.table().clone();
        let done = game.play(Move::Stock).unwrap();
        assert_eq!(game.table().pile(WASTE).top().unwrap().card, card("3S"));
        assert!(game.table().pile(WASTE).top().unwrap().up);
        assert_eq!(game.table().pile(STOCK).len(), 1);
        game.undo(&done);
        assert_eq!(game.table(), &start);
        game.play(Move::Stock).unwrap();
        game.play(Move::Stock).unwrap();
        assert!(game.table().pile(STOCK).is_empty());
        assert!(!game.allows(Move::Stock), "there is no redeal");
    }

    #[test]
    fn each_play_scores_the_length_of_the_run_and_a_turn_of_the_stock_ends_it() {
        let mut game = position(
            "~2S ~9S",
            "7H",
            &[(18, "6S"), (19, "7D"), (20, "8C"), (21, "9H"), (22, "TS")],
            WRAP,
        );
        game.play(play_from(18)).unwrap();
        assert_eq!((game.run(), game.score()), (1, Some(1)));
        game.play(play_from(19)).unwrap();
        assert_eq!((game.run(), game.score()), (2, Some(3)));
        game.play(play_from(20)).unwrap();
        assert_eq!((game.run(), game.score()), (3, Some(6)));
        let turn = game.play(Move::Stock).unwrap();
        assert_eq!((game.run(), game.score()), (0, Some(6)));
        game.undo(&turn);
        assert_eq!((game.run(), game.score()), (3, Some(6)));
        game.play(Move::Stock).unwrap();
        // The 9 of spades is on the waste now, so the 9 of hearts is not
        // played here but the 10 of spades is.
        game.play(play_from(22)).unwrap();
        assert_eq!((game.run(), game.score()), (1, Some(7)));
    }

    #[test]
    fn clearing_a_peak_adds_15_and_clearing_the_third_adds_30_more() {
        let mut game = position("", "5C", &[(0, "4H"), (1, "3S"), (2, "2D")], WRAP);
        game.play(play_from(0)).unwrap();
        assert_eq!(game.score(), Some(1 + 15), "a peak's top card adds 15");
        assert_eq!(game.peaks_cleared(), 1);
        game.play(play_from(1)).unwrap();
        assert_eq!(game.score(), Some(16 + 2 + 15));
        assert_eq!(game.status(), Status::Playing);
        let done = game.play(play_from(2)).unwrap();
        assert_eq!(game.score(), Some(33 + 3 + 15 + 30), "the third adds 30 more");
        assert_eq!(game.status(), Status::Won);
        assert!(game.is_won());
        game.undo(&done);
        assert_eq!(game.score(), Some(33));
        assert_eq!(game.status(), Status::Playing);
    }

    #[test]
    fn the_game_is_lost_when_the_stock_is_empty_and_no_free_card_fits() {
        let stuck = position("", "7H", &[(18, "2S"), (19, "KD")], WRAP);
        assert_eq!(stuck.status(), Status::Lost);
        let more = position("~5S", "7H", &[(18, "2S"), (19, "KD")], WRAP);
        assert_eq!(more.status(), Status::Playing, "a card in the stock can still be turned");
        let moving = position("", "7H", &[(18, "2S"), (19, "6D")], WRAP);
        assert_eq!(moving.status(), Status::Playing);
    }

    #[test]
    fn the_options_are_kept_and_the_key_ignores_the_run() {
        let game = TriPeaks::new(1, PLAIN);
        assert_eq!(game.options(), PLAIN);
        assert_eq!(game.cards_left(), 28);
        let mut run = game.clone();
        run.run = 5;
        assert_eq!(run.key(), game.key());
    }

    #[test]
    fn thousands_of_random_plays_undo_and_redo_exactly() {
        random_plays_undo_and_redo(|seed| TriPeaks::new(seed, WRAP), 300, 70);
        random_plays_undo_and_redo(|seed| TriPeaks::new(seed, PLAIN), 300, 70);
    }

    #[test]
    fn history_goes_back_to_the_deal_and_forward_again() {
        let mut game = TriPeaks::new(2, WRAP);
        let deal = game.table().clone();
        let mut history = History::new();
        for _ in 0..12 {
            let Some(&mv) = game.legal_moves().first() else { break };
            history.play(&mut game, mv).unwrap();
        }
        while history.undo(&mut game).is_some() {}
        assert_eq!(game.table(), &deal);
        assert_eq!((game.score(), game.run()), (Some(0), 0));
    }
}
