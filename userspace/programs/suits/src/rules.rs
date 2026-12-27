// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What every game answers, so the play code and the solver treat
//! Klondike, Spider, FreeCell, TriPeaks and Pyramid alike.
//!
//! The five games share one shape: a [`Table`] of piles, each pile a list
//! of [`Slot`]s (a card and whether it is face up), and a small set of
//! [`Move`]s. They are a trait, [`Rules`], over five structs rather than an
//! enum over them because the solver and [`History`] are written once as
//! generic functions and run on a game's own type, with no match on the
//! game in the hot loop; the play code, which must hold any of the five,
//! wraps them in an enum of its own.
//!
//! A move is done with [`Rules::perform`], which returns a [`Done`] holding
//! what [`Rules::undo`] needs to take it back exactly: the card turned up,
//! the runs taken off, the score before. Undo is the inverse of perform on
//! the table, the score and the move count, so a [`History`] can go back to
//! the deal and forward again. When something is wrong with a game, the
//! unit tests of the game's own module hold its hand-made positions.
//!
//! ```
//! use suits::klondike::{Draw, Klondike, Options, Scoring};
//! use suits::rules::{History, Move, Rules};
//!
//! let mut game = Klondike::new(7, Options { draw: Draw::One, scoring: Scoring::Standard });
//! let mut history = History::new();
//! history.play(&mut game, Move::Stock).unwrap();
//! let after_the_draw = game.table().clone();
//! history.undo(&mut game);
//! assert_eq!(game.moves_made(), 0);
//! history.redo(&mut game);
//! assert_eq!(game.table(), &after_the_draw);
//! ```

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::cards::Card;

/// The number of kinds of pile.
const KINDS: usize = 5;

/// What a pile is for. The kinds are in the order a [`Table`] lists them.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub enum PileKind {
    /// The face-down cards waiting to be turned or dealt.
    Stock,
    /// The cards turned from the stock.
    Waste,
    /// A pile that cards are built up on, Spider's finished runs, or
    /// Pyramid's discard pile.
    Foundation,
    /// A FreeCell free cell, holding one card.
    Cell,
    /// A column of the table, or one place of TriPeaks' peaks or of
    /// Pyramid, which holds one card or none.
    Column,
}

/// The name of one pile: its kind and its number among the piles of that
/// kind, from 0.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct PileId {
    /// The kind.
    pub kind: PileKind,
    /// The number within the kind.
    pub number: u8,
}

impl PileId {
    /// The pile of `kind` with `number`.
    #[must_use]
    pub const fn new(kind: PileKind, number: u8) -> PileId {
        PileId { kind, number }
    }
}

/// A card in a pile and whether it shows its face.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Slot {
    /// The card.
    pub card: Card,
    /// Whether the card is face up.
    pub up: bool,
}

/// One pile of cards, the bottom first and the top last.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pile {
    id: PileId,
    cards: Vec<Slot>,
}

impl Pile {
    /// The pile's name.
    #[must_use]
    pub fn id(&self) -> PileId {
        self.id
    }

    /// The cards, the bottom first.
    #[must_use]
    pub fn cards(&self) -> &[Slot] {
        &self.cards
    }

    /// How many cards the pile holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cards.len()
    }

    /// Whether the pile holds no card.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    /// The top card, if any.
    #[must_use]
    pub fn top(&self) -> Option<Slot> {
        self.cards.last().copied()
    }

    /// How many of the pile's cards are face up.
    #[must_use]
    pub fn up_count(&self) -> usize {
        self.cards.iter().filter(|slot| slot.up).count()
    }

    /// Turns the top card face up if it is face down; whether it did.
    pub(crate) fn turn_top_up(&mut self) -> bool {
        match self.cards.last_mut() {
            Some(slot) if !slot.up => {
                slot.up = true;
                true
            }
            _ => false,
        }
    }

    /// Turns the top card face down.
    pub(crate) fn turn_top_down(&mut self) {
        if let Some(slot) = self.cards.last_mut() {
            slot.up = false;
        }
    }

    /// Puts a card on top.
    pub(crate) fn push(&mut self, card: Card, up: bool) {
        self.cards.push(Slot { card, up });
    }

    /// Takes the top card off.
    pub(crate) fn pop(&mut self) -> Option<Slot> {
        self.cards.pop()
    }
}

/// Every pile of a game, ordered by kind and then by number.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Table {
    piles: Vec<Pile>,
    starts: [usize; KINDS + 1],
}

impl Table {
    /// A table of empty piles: `counts[k]` piles of the kind in place `k`
    /// of [`PileKind`].
    pub(crate) fn new(counts: [usize; KINDS]) -> Table {
        const KIND_ORDER: [PileKind; KINDS] = [
            PileKind::Stock,
            PileKind::Waste,
            PileKind::Foundation,
            PileKind::Cell,
            PileKind::Column,
        ];
        let mut piles = Vec::new();
        let mut starts = [0; KINDS + 1];
        for (place, &kind) in KIND_ORDER.iter().enumerate() {
            starts[place] = piles.len();
            for number in 0..counts[place] {
                // A game has at most a few dozen piles of one kind.
                let id = PileId::new(kind, number as u8);
                piles.push(Pile { id, cards: Vec::new() });
            }
        }
        starts[KINDS] = piles.len();
        Table { piles, starts }
    }

    /// The pile `id` names, or `None` when the game has no such pile.
    #[must_use]
    pub fn get(&self, id: PileId) -> Option<&Pile> {
        let index = self.starts[id.kind as usize] + usize::from(id.number);
        (index < self.starts[id.kind as usize + 1]).then(|| &self.piles[index])
    }

    /// The pile `id` names. The game's own ids always exist.
    pub(crate) fn pile(&self, id: PileId) -> &Pile {
        &self.piles[self.starts[id.kind as usize] + usize::from(id.number)]
    }

    /// The pile `id` names, to change.
    pub(crate) fn pile_mut(&mut self, id: PileId) -> &mut Pile {
        let index = self.starts[id.kind as usize] + usize::from(id.number);
        &mut self.piles[index]
    }

    /// Every pile, ordered by kind and number.
    #[must_use]
    pub fn piles(&self) -> &[Pile] {
        &self.piles
    }

    /// The piles of one kind, ordered by number.
    #[must_use]
    pub fn of(&self, kind: PileKind) -> &[Pile] {
        &self.piles[self.starts[kind as usize]..self.starts[kind as usize + 1]]
    }

    /// How many cards lie on the table, in every pile.
    #[must_use]
    pub fn card_count(&self) -> usize {
        self.piles.iter().map(Pile::len).sum()
    }

    /// Moves the top `count` cards of `from` onto `to`, keeping their
    /// order and which are face up.
    pub(crate) fn carry(&mut self, from: PileId, to: PileId, count: usize) {
        let source = self.pile_mut(from);
        let moved = source.cards.split_off(source.cards.len() - count);
        self.pile_mut(to).cards.extend(moved);
    }

    /// A number that equals another position's only when the two have the
    /// same cards in the same places and `extra` agrees; any two the
    /// players could not tell apart by their moves are meant to agree. The
    /// piles of the kinds in `unordered` may swap places without changing
    /// the key, which merges positions that differ only by the order of
    /// the columns or of the free cells. The piles of the kinds in
    /// `ignored` are left out, for a game that stands for them in `extra`.
    ///
    /// The key is a 128-bit hash: two different positions share one with
    /// odds far below any search's budget, and a won line found by the
    /// solver is checked by replaying it through the rules anyway.
    #[must_use]
    pub fn key(&self, unordered: &[PileKind], ignored: &[PileKind], extra: u64) -> u128 {
        let mut lanes = (mix(LANE_A, extra), mix(LANE_B, extra));
        for kind in [
            PileKind::Stock,
            PileKind::Waste,
            PileKind::Foundation,
            PileKind::Cell,
            PileKind::Column,
        ] {
            if ignored.contains(&kind) {
                continue;
            }
            let mut hashes: Vec<(u64, u64)> = self
                .of(kind)
                .iter()
                .map(|pile| (pile_hash(pile, LANE_A), pile_hash(pile, LANE_B)))
                .collect();
            if unordered.contains(&kind) {
                hashes.sort_unstable();
            }
            for (a, b) in hashes {
                lanes = (mix(lanes.0, a), mix(lanes.1, b));
            }
            lanes = (mix(lanes.0, kind as u64), mix(lanes.1, kind as u64));
        }
        (u128::from(lanes.0) << 64) | u128::from(lanes.1)
    }
}

/// The start of the key's first 64 bits.
const LANE_A: u64 = 0x243F_6A88_85A3_08D3;
/// The start of the key's last 64 bits.
const LANE_B: u64 = 0x1319_8A2E_0370_7344;

/// One round of a 64-bit mixer: folds `value` into `state`.
fn mix(state: u64, value: u64) -> u64 {
    let mut x = (state ^ value).wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// The hash of a pile's cards from `seed`. The copy of a card is left out,
/// as two copies of one card cannot be told apart in play.
fn pile_hash(pile: &Pile, seed: u64) -> u64 {
    let mut hash = mix(seed, pile.len() as u64);
    for slot in pile.cards() {
        let code = (slot.card.suit.index() as u64) << 6
            | u64::from(slot.card.rank.number()) << 1
            | u64::from(slot.up);
        hash = mix(hash, code);
    }
    hash
}

/// A move a player can make.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum Move {
    /// Takes the top `count` cards of one pile and puts them on another.
    /// Foundations are reached the same way as any other pile.
    Carry {
        /// The pile the cards leave.
        from: PileId,
        /// The pile they go to.
        to: PileId,
        /// How many cards, from the top.
        count: u8,
    },
    /// Klondike: turns cards from the stock to the waste, or puts the waste
    /// back as the stock when the stock is empty. Spider: deals a row.
    /// TriPeaks: turns the top card of the stock onto the waste. Pyramid:
    /// turns one card, or puts the waste back as the stock.
    Stock,
    /// Pyramid: takes two free cards whose values add up to 13 to the
    /// discard pile. The order of the two does not matter.
    Pair {
        /// One of the two piles.
        a: PileId,
        /// The other.
        b: PileId,
    },
}

/// A run of Spider's taken off a column to a foundation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunOff {
    /// The column the run left.
    pub column: PileId,
    /// The foundation it went to.
    pub foundation: PileId,
    /// Whether the card the run uncovered was turned face up.
    pub turned: bool,
}

/// What a move did besides the move itself, kept to take it back.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Effect {
    /// A [`Move::Carry`].
    Carried {
        /// Whether the card under the moved cards was turned face up.
        turned: bool,
        /// Runs taken off by the move.
        runs_off: Vec<RunOff>,
    },
    /// A [`Move::Stock`].
    Stocked {
        /// How many cards moved.
        moved: u8,
        /// Runs taken off by the cards dealt.
        runs_off: Vec<RunOff>,
    },
    /// A [`Move::Pair`].
    Paired,
    /// A [`Move::Carry`] or [`Move::Stock`] of TriPeaks.
    Peaks {
        /// The length of the run of plays before the move.
        run_before: u32,
    },
}

/// A move that was done, with what undoing it needs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Done {
    /// The move.
    pub mv: Move,
    /// The score before the move.
    pub score_before: i32,
    /// What the move did besides moving.
    pub effect: Effect,
}

/// How a game stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    /// There are moves to make and the goal is not reached.
    Playing,
    /// The goal is reached.
    Won,
    /// No move can lead anywhere.
    Lost,
}

/// The error of a move the rules do not allow.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Illegal;

impl fmt::Display for Illegal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the rules do not allow that move here")
    }
}

impl std::error::Error for Illegal {}

/// What every game answers.
pub trait Rules: Clone + Send {
    /// The piles and their cards.
    fn table(&self) -> &Table;

    /// Whether `mv` is legal here. Safe for any move, including one that
    /// names a pile the game does not have.
    fn allows(&self, mv: Move) -> bool;

    /// Every legal move.
    fn legal_moves(&self) -> Vec<Move>;

    /// Does a legal move and returns what undoes it. The caller has made
    /// sure `mv` is legal: [`Rules::play`] checks it first.
    fn perform(&mut self, mv: Move) -> Done;

    /// Takes back the last move done, which `done` describes. The table,
    /// the score and the move count come back exactly.
    fn undo(&mut self, done: &Done);

    /// Whether the goal is reached. Cheaper than [`Rules::status`], which
    /// also looks for a lost game.
    fn is_won(&self) -> bool;

    /// Whether the game is won, lost or going on.
    fn status(&self) -> Status;

    /// The score, or `None` in a game or a choice that keeps none.
    fn score(&self) -> Option<i32>;

    /// How many moves are done, counting each move once.
    fn moves_made(&self) -> u32;

    /// A key of the position for the solver's table of positions seen.
    /// Positions that play alike have one key; see [`Table::key`].
    fn key(&self) -> u128;

    /// The moves a search tries from this position, each a line of moves
    /// to make one after another. Where the rules allow moves that change
    /// nothing a search can use (Klondike's turning of the stock to bring a
    /// card to the waste), a game gives the whole line in one step, so the
    /// search does not wander through those positions one by one. The
    /// default is each legal move alone.
    fn search_moves(&self) -> Vec<Vec<Move>> {
        self.legal_moves().into_iter().map(|mv| vec![mv]).collect()
    }

    /// Does `mv` if it is legal.
    ///
    /// # Errors
    ///
    /// [`Illegal`] when the rules do not allow `mv`; nothing changes.
    fn play(&mut self, mv: Move) -> Result<Done, Illegal> {
        if self.allows(mv) { Ok(self.perform(mv)) } else { Err(Illegal) }
    }

    /// The legal moves that send the top card of a pile to its
    /// foundation.
    fn foundation_moves(&self) -> Vec<Move> {
        self.legal_moves()
            .into_iter()
            .filter(|mv| match mv {
                Move::Carry { from, to, .. } => {
                    to.kind == PileKind::Foundation && from.kind != PileKind::Foundation
                }
                Move::Stock | Move::Pair { .. } => false,
            })
            .collect()
    }

    /// The moves that finish the game by themselves, in order, when every
    /// card is face up and the stock is empty and the cards can all go up
    /// to the foundations one after another; empty otherwise. A game whose
    /// foundations are not fed one card at a time (Spider) never
    /// has any.
    fn finishing_moves(&self) -> Vec<Move> {
        let table = self.table();
        let hidden = table.piles().iter().any(|pile| {
            pile.cards().iter().any(|slot| !slot.up)
                || pile.id().kind == PileKind::Stock && !pile.is_empty()
        });
        if hidden || self.status() == Status::Won {
            return Vec::new();
        }
        let mut game = self.clone();
        let mut line = Vec::new();
        while let Some(&mv) = game.foundation_moves().first() {
            game.perform(mv);
            line.push(mv);
        }
        if game.status() == Status::Won { line } else { Vec::new() }
    }
}

/// The moves done and undone in a game, for undo and redo as far back as
/// the deal.
#[derive(Clone, Debug, Default)]
pub struct History {
    done: Vec<Done>,
    undone: Vec<Move>,
}

impl History {
    /// An empty history, as at the deal.
    #[must_use]
    pub fn new() -> History {
        History::default()
    }

    /// Does `mv` in `game` and remembers it. A move after an undo ends the
    /// redo of the moves undone.
    ///
    /// # Errors
    ///
    /// [`Illegal`] when the rules do not allow `mv`; nothing changes.
    pub fn play<G: Rules>(&mut self, game: &mut G, mv: Move) -> Result<(), Illegal> {
        let done = game.play(mv)?;
        self.done.push(done);
        self.undone.clear();
        Ok(())
    }

    /// Takes back the last move, which it returns, or `None` at the deal.
    pub fn undo<G: Rules>(&mut self, game: &mut G) -> Option<Move> {
        let done = self.done.pop()?;
        game.undo(&done);
        self.undone.push(done.mv);
        Some(done.mv)
    }

    /// Does again the last move taken back, which it returns, or `None`
    /// when none was.
    pub fn redo<G: Rules>(&mut self, game: &mut G) -> Option<Move> {
        let mv = self.undone.pop()?;
        self.done.push(game.perform(mv));
        Some(mv)
    }

    /// Whether [`History::undo`] has a move to take back.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    /// Whether [`History::redo`] has a move to do again.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// The moves done, the first first.
    pub fn moves(&self) -> impl Iterator<Item = Move> + '_ {
        self.done.iter().map(|done| done.mv)
    }

    /// The moves that redo would do, the next first.
    pub fn redoable(&self) -> impl Iterator<Item = Move> + '_ {
        self.undone.iter().rev().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::table;

    #[test]
    fn piles_are_found_by_kind_and_number() {
        let t = table(&[
            (PileKind::Foundation, "AS"),
            (PileKind::Foundation, ""),
            (PileKind::Column, "~KH QS"),
        ]);
        assert_eq!(t.of(PileKind::Foundation).len(), 2);
        assert_eq!(t.of(PileKind::Column).len(), 1);
        assert_eq!(t.get(PileId::new(PileKind::Column, 0)).map(Pile::len), Some(2));
        assert!(t.get(PileId::new(PileKind::Column, 1)).is_none());
        assert!(t.get(PileId::new(PileKind::Stock, 0)).is_none());
        assert_eq!(t.card_count(), 3);
    }

    #[test]
    fn carry_keeps_order_and_faces() {
        let mut t = table(&[(PileKind::Column, "~KH QS JD"), (PileKind::Column, "")]);
        let a = PileId::new(PileKind::Column, 0);
        let b = PileId::new(PileKind::Column, 1);
        t.carry(a, b, 2);
        assert_eq!(t.pile(a).len(), 1);
        assert_eq!(t.pile(b).cards()[0].card.rank.number(), 12);
        assert!(t.pile(b).cards().iter().all(|slot| slot.up));
        assert!(!t.pile(a).cards()[0].up);
    }

    #[test]
    fn keys_agree_for_swapped_columns_only_when_columns_are_unordered() {
        let one = table(&[(PileKind::Column, "KH"), (PileKind::Column, "QS")]);
        let two = table(&[(PileKind::Column, "QS"), (PileKind::Column, "KH")]);
        assert_eq!(one.key(&[PileKind::Column], &[], 0), two.key(&[PileKind::Column], &[], 0));
        assert_ne!(one.key(&[], &[], 0), two.key(&[], &[], 0));
    }

    #[test]
    fn keys_tell_face_up_from_face_down_and_the_extra_number() {
        let up = table(&[(PileKind::Column, "KH")]);
        let down = table(&[(PileKind::Column, "~KH")]);
        assert_ne!(up.key(&[], &[], 0), down.key(&[], &[], 0));
        assert_ne!(up.key(&[], &[], 0), up.key(&[], &[], 1));
    }

    #[test]
    fn keys_leave_out_the_piles_of_ignored_kinds() {
        let one = table(&[(PileKind::Stock, "~2S"), (PileKind::Column, "KH")]);
        let two = table(&[(PileKind::Stock, "~3S"), (PileKind::Column, "KH")]);
        assert_ne!(one.key(&[], &[], 0), two.key(&[], &[], 0));
        assert_eq!(one.key(&[], &[PileKind::Stock], 0), two.key(&[], &[PileKind::Stock], 0));
    }

    #[test]
    fn keys_ignore_which_copy_of_a_card_it_is() {
        let mut first = table(&[(PileKind::Column, "KH")]);
        let second = table(&[(PileKind::Column, "KH")]);
        first.pile_mut(PileId::new(PileKind::Column, 0)).cards[0].card.copy = 5;
        assert_eq!(first.key(&[], &[], 0), second.key(&[], &[], 0));
    }
}
