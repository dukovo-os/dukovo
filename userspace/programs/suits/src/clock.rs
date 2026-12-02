// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Clock: thirteen piles of four cards, twelve round a clock face and the
//! kings' pile in the middle.
//!
//! The piles are numbered by rank: 0 is the aces' (one o'clock), 11 the
//! queens' (twelve) and 12 the kings'. The cards are dealt face down, one
//! to each pile in turn. The top card of the kings' pile turns first; a card
//! turned goes face up under the pile of its rank, and the next card comes
//! from the top of that pile. Each pile therefore holds its face-up cards
//! at the bottom, all of its own rank, and its face-down cards above.
//!
//! The game ends when the fourth king turns: it is won if every card is
//! face up by then and lost otherwise. A pile whose cards are all face up
//! while it is the one to turn from can happen only then, so the end is
//! found by that test alone. The one move is [`Move::Turn`], and there is
//! no score.

use crate::cards::{shuffle, standard_deck};
use crate::rules::{Done, Effect, Move, PileId, PileKind, Rules, Slot, Status, Table};

/// The number of the kings' pile, where the first card turns from.
const KINGS: u8 = 12;

/// A game of Clock.
#[derive(Clone, Debug)]
pub struct Clock {
    table: Table,
    current: u8,
    moves: u32,
}

impl Clock {
    /// The game that `seed` deals.
    #[must_use]
    pub fn new(seed: u64) -> Clock {
        let mut deck = standard_deck();
        shuffle(&mut deck, seed);
        let mut table = Table::new([0, 0, 0, 0, 0, 13]);
        for (place, card) in deck.into_iter().enumerate() {
            table.pile_mut(pile_id((place % 13) as u8)).push(card, false);
        }
        Clock { table, current: KINGS, moves: 0 }
    }

    /// A game on a hand-made table, the next card to come from the pile
    /// `current`.
    #[cfg(test)]
    pub(crate) fn from_table(table: Table, current: u8) -> Clock {
        Clock { table, current, moves: 0 }
    }

    /// The pile the next card comes from: the one the last card turned
    /// belongs under, or the kings' at the start.
    #[must_use]
    pub fn next_pile(&self) -> PileId {
        pile_id(self.current)
    }

    /// How many kings are turned.
    #[must_use]
    pub fn kings_turned(&self) -> usize {
        self.table.pile(pile_id(KINGS)).up_count()
    }

    fn can_turn(&self) -> bool {
        self.table.pile(self.next_pile()).top().is_some_and(|slot| !slot.up)
    }
}

fn pile_id(number: u8) -> PileId {
    PileId::new(PileKind::Clock, number)
}

impl Rules for Clock {
    fn table(&self) -> &Table {
        &self.table
    }

    fn allows(&self, mv: Move) -> bool {
        mv == Move::Turn && self.can_turn()
    }

    fn legal_moves(&self) -> Vec<Move> {
        if self.can_turn() { vec![Move::Turn] } else { Vec::new() }
    }

    fn perform(&mut self, mv: Move) -> Done {
        let from = self.current;
        let Some(Slot { card, .. }) = self.table.pile_mut(pile_id(from)).pop() else {
            unreachable!("Turn is legal only with a card to turn");
        };
        self.current = card.rank.number() - 1;
        self.table.pile_mut(pile_id(self.current)).push_bottom(Slot { card, up: true });
        self.moves += 1;
        Done { mv, score_before: 0, effect: Effect::Turned { from } }
    }

    fn undo(&mut self, done: &Done) {
        let Effect::Turned { from } = done.effect else {
            unreachable!("a Clock move has the effect Clock gives it");
        };
        if let Some(slot) = self.table.pile_mut(pile_id(self.current)).pop_bottom() {
            self.table.pile_mut(pile_id(from)).push(slot.card, false);
        }
        self.current = from;
        self.moves -= 1;
    }

    fn is_won(&self) -> bool {
        self.table.piles().iter().all(|pile| pile.cards().iter().all(|slot| slot.up))
    }

    fn status(&self) -> Status {
        if self.is_won() {
            Status::Won
        } else if self.can_turn() {
            Status::Playing
        } else {
            Status::Lost
        }
    }

    fn score(&self) -> Option<i32> {
        None
    }

    fn moves_made(&self) -> u32 {
        self.moves
    }

    fn key(&self) -> u128 {
        self.table.key(&[], &[], u64::from(self.current))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{History, Pile};
    use crate::testing::{card, card_ids, random_plays_undo_and_redo, table};

    /// A table of thirteen piles, each given bottom first.
    fn piles(spec: [&str; 13]) -> Table {
        let spec: Vec<(PileKind, &str)> =
            spec.iter().map(|cards| (PileKind::Clock, *cards)).collect();
        table(&spec)
    }

    #[test]
    fn a_deal_has_thirteen_piles_of_four_face_down_cards() {
        let game = Clock::new(4);
        assert_eq!(game.table().of(PileKind::Clock).len(), 13);
        for pile in game.table().of(PileKind::Clock) {
            assert_eq!(pile.len(), 4);
            assert_eq!(pile.up_count(), 0);
        }
        assert_eq!(card_ids(game.table()).len(), 52);
        assert_eq!(game.next_pile(), pile_id(12));
        assert_eq!(game.status(), Status::Playing);
        assert_eq!(game.score(), None);
    }

    #[test]
    fn a_seed_gives_the_same_deal() {
        assert_eq!(Clock::new(9).table(), Clock::new(9).table());
        assert_ne!(Clock::new(9).table(), Clock::new(10).table());
    }

    #[test]
    fn a_card_turned_goes_face_up_under_the_pile_of_its_rank() {
        let mut game = Clock::from_table(
            piles(["", "", "", "", "~2D", "", "", "", "", "", "", "~3C", "~AS ~5H"]),
            12,
        );
        let before = game.table().clone();
        assert_eq!(game.legal_moves(), [Move::Turn]);
        let done = game.play(Move::Turn).unwrap();
        let five = game.table().pile(pile_id(4));
        assert_eq!(five.len(), 2);
        assert_eq!(five.cards()[0].card, card("5H"));
        assert!(five.cards()[0].up);
        assert!(!five.cards()[1].up);
        assert_eq!(game.table().pile(pile_id(12)).len(), 1);
        assert_eq!(game.next_pile(), pile_id(4));
        assert_eq!(game.moves_made(), 1);
        game.undo(&done);
        assert_eq!(game.table(), &before);
        assert_eq!(game.next_pile(), pile_id(12));
        assert_eq!(game.moves_made(), 0);
    }

    #[test]
    fn a_king_turns_under_the_kings_and_the_next_card_comes_from_them_again() {
        let mut game = Clock::from_table(
            piles(["", "", "", "", "", "", "", "", "", "", "", "", "~2D ~KH"]),
            12,
        );
        game.play(Move::Turn).unwrap();
        assert_eq!(game.next_pile(), pile_id(12));
        assert_eq!(game.kings_turned(), 1);
        assert_eq!(game.table().pile(pile_id(12)).cards()[0].card, card("KH"));
    }

    #[test]
    fn only_turn_is_a_move_and_only_with_a_card_to_turn() {
        let game = Clock::new(1);
        assert!(!game.allows(Move::Stock));
        let ended = Clock::from_table(
            piles(["", "", "", "", "", "", "", "", "", "", "", "", "KH KS KD KC"]),
            12,
        );
        assert!(!ended.allows(Move::Turn));
        assert!(ended.legal_moves().is_empty());
    }

    #[test]
    fn the_fourth_king_with_a_card_still_face_down_loses_and_all_face_up_wins() {
        let lost = Clock::from_table(
            piles(["~3S", "", "", "", "", "", "", "", "", "", "", "", "KH KS KD KC"]),
            12,
        );
        assert_eq!(lost.status(), Status::Lost);
        let won = Clock::from_table(
            piles(["3S", "", "", "", "", "", "", "", "", "", "", "", "KH KS KD KC"]),
            12,
        );
        assert_eq!(won.status(), Status::Won);
        assert!(won.is_won());
    }

    #[test]
    fn played_through_every_game_ends_at_the_fourth_king_with_both_endings_seen() {
        let (mut won, mut lost) = (0, 0);
        for seed in 0..1500 {
            let mut game = Clock::new(seed);
            let mut turns = 0;
            while game.status() == Status::Playing {
                game.play(Move::Turn).unwrap();
                turns += 1;
                assert!(turns <= 52, "seed {seed} turned more cards than there are");
            }
            assert_eq!(game.kings_turned(), 4, "seed {seed} ended before the fourth king");
            let face_down = game.table().piles().iter().flat_map(Pile::cards).any(|s| !s.up);
            assert_eq!(game.status() == Status::Lost, face_down);
            assert_eq!(game.moves_made(), turns);
            if face_down { lost += 1 } else { won += 1 }
        }
        // About one game in thirteen is won.
        assert!((50..200).contains(&won), "{won} won of 1500");
        assert_eq!(won + lost, 1500);
    }

    #[test]
    fn thousands_of_random_plays_undo_and_redo_exactly() {
        random_plays_undo_and_redo(Clock::new, 400, 60);
    }

    #[test]
    fn history_goes_back_to_the_deal_and_forward_again() {
        let mut game = Clock::new(2);
        let deal = game.table().clone();
        let mut history = History::new();
        for _ in 0..10 {
            history.play(&mut game, Move::Turn).unwrap();
        }
        while history.undo(&mut game).is_some() {}
        assert_eq!(game.table(), &deal);
        assert_eq!(history.redoable().count(), 10);
    }
}
