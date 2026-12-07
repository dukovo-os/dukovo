// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Spider: 104 cards in ten columns, a stock of five rows, and eight
//! foundations that each take one finished run.
//!
//! The deal puts 54 cards in the columns, round by round from the left, so
//! the first four columns hold six and the rest five, the top of each face
//! up; the other 50 are the stock, dealt ten at a time, one to each column,
//! and only when no column is empty. A column builds down regardless of
//! suit, but only a run of one suit moves as a group. A run of one suit
//! from king to ace is taken off at once to the first empty foundation,
//! and the card it uncovers is turned face up. The foundations take no
//! other move, so Spider has no foundation moves and no finishing moves.
//!
//! The score starts at 500, loses 1 for every move and gains 100 for every
//! run; it stays above 0, a floor the design does not name.

use crate::cards::{Card, SuitCount, shuffle, spider_deck};
use crate::rules::{Done, Effect, Move, PileId, PileKind, Rules, RunOff, Status, Table};

const STOCK: PileId = PileId::new(PileKind::Stock, 0);
const COLUMNS: usize = 10;
const FOUNDATIONS: usize = 8;
/// The cards of a run from king to ace.
const RUN: usize = 13;
/// The score at the deal.
const START_SCORE: i32 = 500;

/// A game of Spider.
#[derive(Clone, Debug)]
pub struct Spider {
    table: Table,
    score: i32,
    moves: u32,
}

impl Spider {
    /// The game that `seed` deals, with a deck of `suits`.
    #[must_use]
    pub fn new(seed: u64, suits: SuitCount) -> Spider {
        let mut deck = spider_deck(suits);
        shuffle(&mut deck, seed);
        let mut table = Table::new([1, 0, FOUNDATIONS, 0, COLUMNS]);
        for (place, card) in deck.iter().take(54).enumerate() {
            table.pile_mut(column_id(place % COLUMNS)).push(*card, false);
        }
        for number in 0..COLUMNS {
            table.pile_mut(column_id(number)).turn_top_up();
        }
        for card in &deck[54..] {
            table.pile_mut(STOCK).push(*card, false);
        }
        Spider { table, score: START_SCORE, moves: 0 }
    }

    /// A game on a hand-made table.
    #[cfg(test)]
    pub(crate) fn from_table(table: Table) -> Spider {
        Spider { table, score: START_SCORE, moves: 0 }
    }

    /// How many runs have been taken off.
    #[must_use]
    pub fn runs_made(&self) -> usize {
        self.table.of(PileKind::Foundation).iter().filter(|pile| !pile.is_empty()).count()
    }

    /// How many cards at the top of `column` are face up, of one suit and
    /// in descending order: the most that can move together.
    fn run_length(&self, column: PileId) -> usize {
        let cards = self.table.pile(column).cards();
        let Some(mut above) = cards.last().filter(|slot| slot.up).map(|slot| slot.card) else {
            return 0;
        };
        let mut length = 1;
        for slot in cards.iter().rev().skip(1) {
            if !slot.up || slot.card.suit != above.suit || !continues(slot.card, above) {
                break;
            }
            above = slot.card;
            length += 1;
        }
        length
    }

    fn carry_allowed(&self, from: PileId, to: PileId, count: usize) -> bool {
        let (Some(source), Some(target)) = (self.table.get(from), self.table.get(to)) else {
            return false;
        };
        if from.kind != PileKind::Column || to.kind != PileKind::Column || from == to {
            return false;
        }
        if count == 0 || count > self.run_length(from) {
            return false;
        }
        let bottom = source.cards()[source.len() - count].card;
        target.top().is_none_or(|top| continues(top.card, bottom))
    }

    fn add_score(&mut self, delta: i32) {
        self.score = (self.score + delta).max(0);
    }

    /// Takes the finished run off each of `columns` that has one.
    fn take_runs_off(&mut self, columns: impl Iterator<Item = PileId>) -> Vec<RunOff> {
        let mut runs_off = Vec::new();
        for column in columns {
            if self.run_length(column) < RUN {
                continue;
            }
            let Some(foundation) =
                self.table.of(PileKind::Foundation).iter().find(|pile| pile.is_empty())
            else {
                continue;
            };
            let foundation = foundation.id();
            self.table.carry(column, foundation, RUN);
            let turned = self.table.pile_mut(column).turn_top_up();
            self.add_score(100);
            runs_off.push(RunOff { column, foundation, turned });
        }
        runs_off
    }

    fn put_runs_back(&mut self, runs_off: &[RunOff]) {
        for run in runs_off.iter().rev() {
            if run.turned {
                self.table.pile_mut(run.column).turn_top_down();
            }
            self.table.carry(run.foundation, run.column, RUN);
        }
    }
}

fn column_id(number: usize) -> PileId {
    PileId::new(PileKind::Column, number as u8)
}

/// Whether `lower` is the rank just under `upper`'s.
fn continues(upper: Card, lower: Card) -> bool {
    upper.rank.number() == lower.rank.number() + 1
}

impl Rules for Spider {
    fn table(&self) -> &Table {
        &self.table
    }

    fn allows(&self, mv: Move) -> bool {
        match mv {
            Move::Stock => {
                !self.table.pile(STOCK).is_empty()
                    && self.table.of(PileKind::Column).iter().all(|column| !column.is_empty())
            }
            Move::Pair { .. } => false,
            Move::Carry { from, to, count } => self.carry_allowed(from, to, usize::from(count)),
        }
    }

    fn legal_moves(&self) -> Vec<Move> {
        let mut moves = Vec::new();
        if self.allows(Move::Stock) {
            moves.push(Move::Stock);
        }
        for source in self.table.of(PileKind::Column) {
            for target in self.table.of(PileKind::Column) {
                for count in 1..=self.run_length(source.id()) {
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
        self.add_score(-1);
        let effect = match mv {
            Move::Carry { from, to, count } => {
                self.table.carry(from, to, usize::from(count));
                let turned = self.table.pile_mut(from).turn_top_up();
                let runs_off = self.take_runs_off(std::iter::once(to));
                Effect::Carried { turned, runs_off }
            }
            Move::Stock => {
                for number in 0..COLUMNS {
                    if let Some(slot) = self.table.pile_mut(STOCK).pop() {
                        self.table.pile_mut(column_id(number)).push(slot.card, true);
                    }
                }
                let runs_off = self.take_runs_off((0..COLUMNS).map(column_id));
                Effect::Stocked { moved: COLUMNS as u8, runs_off }
            }
            Move::Pair { .. } => unreachable!("Spider has no Pair move"),
        };
        self.moves += 1;
        Done { mv, score_before, effect }
    }

    fn undo(&mut self, done: &Done) {
        match (&done.mv, &done.effect) {
            (&Move::Carry { from, to, count }, Effect::Carried { turned, runs_off }) => {
                self.put_runs_back(runs_off);
                if *turned {
                    self.table.pile_mut(from).turn_top_down();
                }
                self.table.carry(to, from, usize::from(count));
            }
            (Move::Stock, Effect::Stocked { runs_off, .. }) => {
                self.put_runs_back(runs_off);
                for number in (0..COLUMNS).rev() {
                    if let Some(slot) = self.table.pile_mut(column_id(number)).pop() {
                        self.table.pile_mut(STOCK).push(slot.card, false);
                    }
                }
            }
            _ => unreachable!("a Spider move has the effect Spider gives it"),
        }
        self.score = done.score_before;
        self.moves -= 1;
    }

    fn is_won(&self) -> bool {
        self.runs_made() == FOUNDATIONS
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
        self.table.key(&[PileKind::Column, PileKind::Foundation], &[], 0)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::cards::Suit;
    use crate::rules::{History, Pile};
    use crate::testing::{card_ids, column, random_plays_undo_and_redo, table};

    fn carry(from: u8, to: u8, count: u8) -> Move {
        Move::Carry { from: column(from), to: column(to), count }
    }

    /// A position from the stock and the columns, each bottom first, with
    /// the eight foundations empty.
    fn position(stock: &str, columns: &[&str]) -> Spider {
        let mut spec = vec![(PileKind::Stock, stock)];
        spec.extend([(PileKind::Foundation, ""); FOUNDATIONS]);
        spec.extend(columns.iter().map(|cards| (PileKind::Column, *cards)));
        Spider::from_table(table(&spec))
    }

    /// Ten columns, the first holding `first` and the rest one face-up card.
    fn ten_columns(first: &str) -> Vec<&str> {
        let mut columns = vec![first];
        columns.extend(["9H"; COLUMNS - 1]);
        columns
    }

    const SPADE_RUN: &str = "KS QS JS TS 9S 8S 7S 6S 5S 4S 3S 2S";

    #[test]
    fn a_deal_puts_six_cards_in_four_columns_and_five_in_the_rest() {
        for suits in [SuitCount::One, SuitCount::Two, SuitCount::Four] {
            let game = Spider::new(3, suits);
            let t = game.table();
            let lengths: Vec<usize> = t.of(PileKind::Column).iter().map(Pile::len).collect();
            assert_eq!(lengths, [6, 6, 6, 6, 5, 5, 5, 5, 5, 5]);
            for column in t.of(PileKind::Column) {
                assert_eq!(column.up_count(), 1);
                assert!(column.top().is_some_and(|slot| slot.up));
            }
            assert_eq!(t.pile(STOCK).len(), 50);
            assert!(t.pile(STOCK).cards().iter().all(|slot| !slot.up));
            assert_eq!(t.card_count(), 104);
            let kinds: HashSet<Suit> =
                t.piles().iter().flat_map(Pile::cards).map(|slot| slot.card.suit).collect();
            assert_eq!(kinds.len(), suits.suits());
        }
    }

    #[test]
    fn a_seed_gives_the_same_deal() {
        let first = Spider::new(11, SuitCount::Two);
        assert_eq!(first.table(), Spider::new(11, SuitCount::Two).table());
        assert_ne!(first.table(), Spider::new(12, SuitCount::Two).table());
        assert_eq!(first.score(), Some(500));
    }

    #[test]
    fn a_card_builds_on_the_next_rank_up_in_any_suit() {
        let game = position("", &["8S", "7H", "7S", "9H"]);
        assert!(game.allows(carry(1, 0, 1)));
        assert!(game.allows(carry(2, 0, 1)));
        assert!(!game.allows(carry(0, 1, 1)));
        assert!(!game.allows(carry(1, 3, 1)));
        assert!(!game.allows(carry(1, 1, 1)));
    }

    #[test]
    fn only_a_run_of_one_suit_moves_as_a_group() {
        let game = position("", &["9H 8H 7H", "TS", "9S 7S", "8S 7S 6H", "~5C 8D 7S"]);
        assert!(game.allows(carry(0, 1, 3)));
        assert!(!game.allows(carry(0, 1, 1)));
        assert!(!game.allows(carry(0, 1, 4)));
        assert!(!game.allows(carry(2, 1, 2)));
        assert!(!game.allows(carry(3, 1, 3)));
        assert!(!game.allows(carry(4, 1, 2)));
    }

    #[test]
    fn an_empty_column_takes_any_run_and_a_face_down_card_stays() {
        let game = position("", &["", "~5C 8D 7D", "~2S"]);
        assert!(game.allows(carry(1, 0, 2)));
        assert!(game.allows(carry(1, 0, 1)));
        assert!(!game.allows(carry(1, 0, 3)));
        assert!(!game.allows(carry(2, 0, 1)));
    }

    #[test]
    fn foundations_and_missing_piles_take_no_move() {
        let game = position("", &["AS"]);
        let foundation = PileId::new(PileKind::Foundation, 0);
        assert!(!game.allows(Move::Carry { from: column(0), to: foundation, count: 1 }));
        assert!(!game.allows(carry(0, 4, 1)));
        assert!(!game.allows(Move::Pair { a: column(0), b: column(1) }));
    }

    #[test]
    fn a_row_is_dealt_one_to_each_column_only_when_none_is_empty() {
        let mut game = position("~2S ~3S ~4S ~5S ~6S ~7S ~8S ~9S ~TS ~JS", &ten_columns("QD"));
        assert!(game.allows(Move::Stock));
        game.play(Move::Stock).unwrap();
        assert!(game.table().pile(STOCK).is_empty());
        let tops: Vec<u8> = game
            .table()
            .of(PileKind::Column)
            .iter()
            .map(|pile| pile.top().unwrap().card.rank.number())
            .collect();
        assert_eq!(tops, [11, 10, 9, 8, 7, 6, 5, 4, 3, 2]);
        assert!(game.table().of(PileKind::Column).iter().all(|pile| pile.top().unwrap().up));
        assert_eq!(game.score(), Some(499));
        assert!(!game.allows(Move::Stock));

        let mut empty_column = ten_columns("QD");
        empty_column[4] = "";
        let blocked = position("~2S ~3S ~4S ~5S ~6S ~7S ~8S ~9S ~TS ~JS", &empty_column);
        assert!(!blocked.allows(Move::Stock));
    }

    #[test]
    fn a_finished_run_is_taken_off_at_once_and_turns_the_card_under_it() {
        let low = format!("~5H {SPADE_RUN}");
        let mut game = position("", &[&low, "AS", "8D"]);
        game.score = 100;
        let before = game.table().clone();
        let done = game.play(carry(1, 0, 1)).unwrap();
        let t = game.table();
        assert_eq!(t.pile(PileId::new(PileKind::Foundation, 0)).len(), 13);
        assert_eq!(t.pile(column(0)).len(), 1);
        assert!(t.pile(column(0)).top().is_some_and(|slot| slot.up));
        assert!(t.pile(column(1)).is_empty());
        assert_eq!(game.score(), Some(199));
        assert_eq!(game.runs_made(), 1);
        game.undo(&done);
        assert_eq!(game.table(), &before);
        assert_eq!(game.score(), Some(100));
        assert_eq!(game.moves_made(), 0);
    }

    #[test]
    fn a_run_stays_when_it_is_not_of_one_suit() {
        let low = "KS QS JS TS 9S 8S 7S 6S 5S 4S 3S 2S";
        let mut game = position("", &[low, "AH"]);
        game.play(carry(1, 0, 1)).unwrap();
        assert_eq!(game.runs_made(), 0);
        assert_eq!(game.table().pile(column(0)).len(), 13);
    }

    #[test]
    fn a_row_dealt_can_finish_a_run_and_undo_gives_it_back() {
        let mut columns = ten_columns("QD");
        columns[3] = SPADE_RUN;
        // The first card of the stock's list goes to the last column, the
        // last card to the first, so the seventh from the start is column 3.
        let mut game = position("~2H ~2H ~2H ~2H ~2H ~2H ~AS ~2H ~2H ~2H", &columns);
        let before = game.table().clone();
        let done = game.play(Move::Stock).unwrap();
        assert_eq!(game.runs_made(), 1);
        assert!(game.table().pile(column(3)).is_empty());
        assert_eq!(game.score(), Some(500 - 1 + 100));
        let Effect::Stocked { moved, runs_off } = &done.effect else {
            panic!("a row dealt is a stock move");
        };
        assert_eq!((*moved, runs_off.len()), (10, 1));
        game.undo(&done);
        assert_eq!(game.table(), &before);
        assert_eq!(game.score(), Some(500));
    }

    #[test]
    fn eight_runs_win_and_a_game_with_no_move_is_lost() {
        let mut spec = vec![(PileKind::Stock, "")];
        let full = format!("{SPADE_RUN} AS");
        spec.extend([(PileKind::Foundation, full.as_str()); FOUNDATIONS]);
        let won = Spider::from_table(table(&spec));
        assert_eq!(won.status(), Status::Won);

        let lost = position("", &["8S", "6H"]);
        assert_eq!(lost.status(), Status::Lost);
        let playing = position("", &["8S", "7H"]);
        assert_eq!(playing.status(), Status::Playing);
    }

    #[test]
    fn the_score_never_goes_below_zero_and_comes_back_on_undo() {
        let mut game = position("", &["8S", "7H"]);
        game.score = 0;
        let done = game.play(carry(1, 0, 1)).unwrap();
        assert_eq!(game.score(), Some(0));
        game.undo(&done);
        assert_eq!(game.score(), Some(0));
    }

    #[test]
    fn a_game_has_no_foundation_moves_and_no_finishing_moves() {
        let game = position("", &["8S", "7H"]);
        assert!(game.foundation_moves().is_empty());
        assert!(game.finishing_moves().is_empty());
    }

    #[test]
    fn thousands_of_random_plays_undo_and_redo_exactly() {
        for suits in [SuitCount::One, SuitCount::Two, SuitCount::Four] {
            random_plays_undo_and_redo(|seed| Spider::new(seed, suits), 150, 200);
        }
    }

    #[test]
    fn history_keeps_every_card_through_a_dealt_row_and_its_undo() {
        let mut game = Spider::new(8, SuitCount::Four);
        let cards = card_ids(game.table());
        let mut history = History::new();
        history.play(&mut game, Move::Stock).unwrap();
        assert_eq!(game.table().pile(STOCK).len(), 40);
        assert_eq!(card_ids(game.table()), cards);
        history.undo(&mut game);
        assert_eq!(game.table().pile(STOCK).len(), 50);
        history.redo(&mut game);
        assert_eq!(game.table().pile(STOCK).len(), 40);
    }
}
