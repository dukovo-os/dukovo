// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`History`]: a game under way. The game is its deal and its list of moves,
//! and that is all that is kept of it. Every moment of the list can be gone
//! to, and the moves after it stay until another move is made there.
//!
//! When a kept game is refused, replay its moves with [`Table::play`] to
//! find the one that is not allowed.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{Card, Deal, Events, Move, Refusal, Seen, Table};

/// The most moves a game holds. A long game has a few hundred; this bounds
/// what a kept file can make the game replay, and its size.
pub const MOST_MOVES: usize = 20_000;
/// The moments between two tables that are held, so that going to any moment
/// plays fewer moves than this.
const EVERY: usize = 32;
/// The version of the kept form.
const VERSION: u8 = 1;

/// A game under way, at one of its moments. Moment 0 is the deal, moment
/// `n` the table after `n` moves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct History {
    deal: Deal,
    moves: Vec<Move>,
    at: usize,
    table: Table,
    /// The table at every `EVERY`th moment, from the deal on.
    marks: Vec<Table>,
    helped: bool,
}

impl History {
    /// The game of `deal`, just dealt; none for a number the solitaire does
    /// not deal.
    #[must_use]
    pub fn new(deal: Deal) -> Option<History> {
        let table = deal.is_sound().then(|| Table::new(deal))?;
        Some(History { deal, moves: Vec::new(), at: 0, table, marks: vec![table], helped: false })
    }

    /// Puts the cards of a new deal that show no face in another order:
    /// another game that a person can't tell from this one.
    #[cfg(test)]
    pub(crate) fn shuffle_hidden(&mut self, random: &mut dukui::Random) {
        self.table.shuffle_hidden(random);
        self.marks = vec![self.table];
    }

    /// The deal.
    #[must_use]
    pub fn deal(&self) -> Deal {
        self.deal
    }

    /// The table at the moment at hand.
    #[must_use]
    pub fn table(&self) -> &Table {
        &self.table
    }

    /// What a person may see now.
    #[must_use]
    pub fn seen(&self) -> Seen {
        self.table.seen()
    }

    /// The number of every card on the table: a list for each pile, in the
    /// order of [`Seen::piles`], its bottom card first. A card has the same
    /// number for as long as the game goes on. It is the card's place in the
    /// deal, so it says nothing of the face of one that lies face down.
    #[must_use]
    pub fn numbers(&self) -> Vec<Vec<u8>> {
        let deal = &self.marks[0];
        let order: Vec<Card> =
            deal.piles().into_iter().flat_map(|pile| deal.pile(pile).iter().copied()).collect();
        let number = |card: &Card| order.iter().position(|dealt| dealt == card).unwrap_or(0) as u8;
        let piles = self.table.piles().into_iter();
        piles.map(|pile| self.table.pile(pile).iter().map(number).collect()).collect()
    }

    /// The moment at hand, which is the number of moves that led to it.
    #[must_use]
    pub fn at(&self) -> usize {
        self.at
    }

    /// The moves of the game, those after the moment at hand too.
    #[must_use]
    pub fn moves(&self) -> &[Move] {
        &self.moves
    }

    /// Whether the game was ever played with help.
    #[must_use]
    pub fn helped(&self) -> bool {
        self.helped
    }

    /// Marks the game as played with help, for good.
    pub fn mark_helped(&mut self) {
        self.helped = true;
    }

    /// Plays `mv` at the moment at hand. The moves after that moment are
    /// gone.
    ///
    /// # Errors
    ///
    /// Why the move is not allowed; the game is as before.
    pub fn play(&mut self, mv: Move) -> Result<Events, Refusal> {
        if self.at >= MOST_MOVES {
            return Err(Refusal::TooLong);
        }
        let events = self.table.play(mv)?;
        self.moves.truncate(self.at);
        self.marks.truncate(self.at / EVERY + 1);
        self.moves.push(mv);
        self.at += 1;
        if self.at.is_multiple_of(EVERY) {
            self.marks.push(self.table);
        }
        Ok(events)
    }

    /// The table at `moment`, or at the last one if `moment` lies past it.
    #[must_use]
    pub fn table_at(&self, moment: usize) -> Table {
        let moment = moment.min(self.moves.len());
        let mark = moment / EVERY;
        let (mut table, from) = if moment >= self.at && self.at >= mark * EVERY {
            (self.table, self.at)
        } else {
            (self.marks[mark], mark * EVERY)
        };
        for &mv in &self.moves[from..moment] {
            table.make(mv, &mut |_| {});
        }
        table
    }

    /// Goes to `moment`, or to the last one if `moment` lies past it.
    pub fn go_to(&mut self, moment: usize) {
        let moment = moment.min(self.moves.len());
        self.table = self.table_at(moment);
        self.at = moment;
    }

    /// Takes the last move back, if there is one.
    pub fn undo(&mut self) -> bool {
        let moved = self.at > 0;
        self.go_to(self.at.saturating_sub(1));
        moved
    }

    /// Makes the move after the moment at hand again, if there is one.
    pub fn redo(&mut self) -> bool {
        let moved = self.at < self.moves.len();
        self.go_to(self.at + 1);
        moved
    }
}

/// What is kept of a game.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Kept<M> {
    version: u8,
    deal: Deal,
    moves: M,
    at: usize,
    helped: bool,
}

impl Serialize for History {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let History { deal, ref moves, at, helped, .. } = *self;
        Kept { version: VERSION, deal, moves, at, helped }.serialize(serializer)
    }
}

/// Every move of a kept game is played again, so a file that says what the
/// rules don't allow is refused. The app limits the size of the file.
impl<'de> Deserialize<'de> for History {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<History, D::Error> {
        let kept = Kept::<Vec<Move>>::deserialize(deserializer)?;
        if kept.version != VERSION {
            return Err(D::Error::custom("a game of another version"));
        }
        if kept.moves.len() > MOST_MOVES || kept.at > kept.moves.len() {
            return Err(D::Error::custom("not that many moves"));
        }
        let mut history =
            History::new(kept.deal).ok_or_else(|| D::Error::custom("no deal of that number"))?;
        for (number, &mv) in kept.moves.iter().enumerate() {
            history
                .play(mv)
                .map_err(|why| D::Error::custom(format_args!("move {}: {why:?}", number + 1)))?;
        }
        history.go_to(kept.at);
        history.helped = kept.helped;
        Ok(history)
    }
}
