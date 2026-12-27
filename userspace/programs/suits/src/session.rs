// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game under way as the window holds it: which of the five, how it
//! was dealt, and the moves done and undone.
//!
//! [`Deal`] is what a saved game and a statistic need to name a game: a
//! kind, its choices and the seed (or FreeCell's number). [`Playing`] is
//! the five games behind one set of methods, so that `play` handles one
//! type and never matches on the game itself. A [`Session`] pairs a game
//! with its [`History`], and replaying a deal's moves ([`Session::replay`])
//! brings back the table, the score and the redo list exactly, which is
//! how `game.json` restores a game.

use serde::{Deserialize, Serialize};

use crate::cards::SuitCount;
use crate::freecell::{Cells, FreeCell};
use crate::klondike::{Draw, Klondike, Options, Scoring};
use crate::pyramid::{self, Passes, Pyramid};
use crate::rules::{History, Move, PileId, Rules, Status, Table};
use crate::solver;
use crate::spider::Spider;
use crate::tripeaks::{self, TriPeaks};

/// One of the five games.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum Kind {
    /// Klondike.
    Klondike,
    /// Spider.
    Spider,
    /// FreeCell.
    FreeCell,
    /// TriPeaks.
    TriPeaks,
    /// Pyramid.
    Pyramid,
}

impl Kind {
    /// The five games in the order the menu shows them.
    pub const ALL: [Kind; 5] =
        [Kind::Klondike, Kind::Spider, Kind::FreeCell, Kind::TriPeaks, Kind::Pyramid];

    /// The game's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Kind::Klondike => "Klondike",
            Kind::Spider => "Spider",
            Kind::FreeCell => "FreeCell",
            Kind::TriPeaks => "TriPeaks",
            Kind::Pyramid => "Pyramid",
        }
    }
}

/// How a game was dealt: enough to deal it again.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Deal {
    /// A Klondike shuffle.
    Klondike {
        /// The shuffle's seed.
        seed: u64,
        /// The options the game was dealt with.
        options: Options,
    },
    /// A Spider shuffle.
    Spider {
        /// The shuffle's seed.
        seed: u64,
        /// The suits in the deck.
        suits: SuitCount,
    },
    /// A numbered FreeCell deal.
    FreeCell {
        /// The deal number, 1 to 1,000,000.
        number: u32,
        /// The free cells, 2 to 4.
        cells: u8,
    },
    /// A TriPeaks shuffle.
    TriPeaks {
        /// The shuffle's seed.
        seed: u64,
        /// Whether king and ace are neighbors.
        wrap: bool,
    },
    /// A Pyramid shuffle.
    Pyramid {
        /// The shuffle's seed.
        seed: u64,
        /// How many times the stock is gone through.
        passes: Passes,
    },
}

impl Deal {
    /// Which game it is.
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Deal::Klondike { .. } => Kind::Klondike,
            Deal::Spider { .. } => Kind::Spider,
            Deal::FreeCell { .. } => Kind::FreeCell,
            Deal::TriPeaks { .. } => Kind::TriPeaks,
            Deal::Pyramid { .. } => Kind::Pyramid,
        }
    }

    /// The name statistics are kept under: the game and the choices that
    /// make one game's results not comparable with another's.
    #[must_use]
    pub fn stat_key(&self) -> String {
        match self {
            Deal::Klondike { options, .. } => {
                let draw = if options.draw == Draw::One { "draw1" } else { "draw3" };
                let scoring =
                    if options.scoring == Scoring::Standard { "standard" } else { "none" };
                format!("klondike-{draw}-{scoring}")
            }
            Deal::Spider { suits, .. } => format!("spider-{}", suits.suits()),
            Deal::FreeCell { cells, .. } => format!("freecell-{cells}"),
            Deal::TriPeaks { wrap, .. } => {
                format!("tripeaks-{}", if *wrap { "wrap" } else { "nowrap" })
            }
            Deal::Pyramid { passes, .. } => format!(
                "pyramid-{}",
                passes.count().map_or_else(|| "unlimited".to_owned(), |count| count.to_string())
            ),
        }
    }

    /// The game this deal makes, or `None` for a FreeCell number out of
    /// range.
    #[must_use]
    pub fn start(&self) -> Option<Playing> {
        Some(match *self {
            Deal::Klondike { seed, options } => Playing::Klondike(Klondike::new(seed, options)),
            Deal::Spider { seed, suits } => Playing::Spider(Spider::new(seed, suits)),
            Deal::FreeCell { number, cells } => {
                let cells = match cells {
                    4 => Cells::Four,
                    3 => Cells::Three,
                    _ => Cells::Two,
                };
                Playing::FreeCell(FreeCell::new(number, cells).ok()?)
            }
            Deal::TriPeaks { seed, wrap } => {
                Playing::TriPeaks(TriPeaks::new(seed, tripeaks::Options { wrap }))
            }
            Deal::Pyramid { seed, passes } => {
                Playing::Pyramid(Pyramid::new(seed, pyramid::Options { passes }))
            }
        })
    }
}

/// A game of any of the five kinds.
#[derive(Clone, Debug)]
pub enum Playing {
    /// Klondike.
    Klondike(Klondike),
    /// Spider.
    Spider(Spider),
    /// FreeCell.
    FreeCell(FreeCell),
    /// TriPeaks.
    TriPeaks(TriPeaks),
    /// Pyramid.
    Pyramid(Pyramid),
}

/// Runs `$body` with `$game` the game inside a [`Playing`].
macro_rules! each {
    ($playing:expr, $game:ident => $body:expr) => {
        match $playing {
            Playing::Klondike($game) => $body,
            Playing::Spider($game) => $body,
            Playing::FreeCell($game) => $body,
            Playing::TriPeaks($game) => $body,
            Playing::Pyramid($game) => $body,
        }
    };
}

impl Playing {
    /// The piles.
    #[must_use]
    pub fn table(&self) -> &Table {
        each!(self, game => game.table())
    }

    /// Whether `mv` is legal.
    #[must_use]
    pub fn allows(&self, mv: Move) -> bool {
        each!(self, game => game.allows(mv))
    }

    /// Every legal move.
    #[must_use]
    pub fn legal_moves(&self) -> Vec<Move> {
        each!(self, game => game.legal_moves())
    }

    /// The moves that send a card to its foundation.
    #[must_use]
    pub fn foundation_moves(&self) -> Vec<Move> {
        each!(self, game => game.foundation_moves())
    }

    /// The moves that finish the game by themselves, or none.
    #[must_use]
    pub fn finishing_moves(&self) -> Vec<Move> {
        each!(self, game => game.finishing_moves())
    }

    /// Won, lost or going on.
    #[must_use]
    pub fn status(&self) -> Status {
        each!(self, game => game.status())
    }

    /// The score, in a game that keeps one.
    #[must_use]
    pub fn score(&self) -> Option<i32> {
        each!(self, game => game.score())
    }

    /// How many moves are done.
    #[must_use]
    pub fn moves_made(&self) -> u32 {
        each!(self, game => game.moves_made())
    }

    /// Which game it is.
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Playing::Klondike(_) => Kind::Klondike,
            Playing::Spider(_) => Kind::Spider,
            Playing::FreeCell(_) => Kind::FreeCell,
            Playing::TriPeaks(_) => Kind::TriPeaks,
            Playing::Pyramid(_) => Kind::Pyramid,
        }
    }

    /// The piles of the peaks or the pyramid whose top card is free, and
    /// for Pyramid the waste when it holds a card; none in another game.
    #[must_use]
    pub fn free_piles(&self) -> Vec<PileId> {
        match self {
            Playing::TriPeaks(game) => tripeaks::free_places(game.table()),
            Playing::Pyramid(game) => pyramid::free_piles(game.table()),
            _ => Vec::new(),
        }
    }

    /// How many cards are left on the peaks or in the pyramid.
    #[must_use]
    pub fn cards_left(&self) -> Option<usize> {
        match self {
            Playing::TriPeaks(game) => Some(game.cards_left()),
            Playing::Pyramid(game) => Some(game.cards_left()),
            _ => None,
        }
    }

    /// The length of the run of plays in TriPeaks.
    #[must_use]
    pub fn run(&self) -> Option<u32> {
        match self {
            Playing::TriPeaks(game) => Some(game.run()),
            _ => None,
        }
    }

    /// The passes through the stock Pyramid has left, or `None` in
    /// another game and in Pyramid with as many as the player likes.
    #[must_use]
    pub fn passes_left(&self) -> Option<u32> {
        match self {
            Playing::Pyramid(game) => game.passes_left(),
            _ => None,
        }
    }

    /// How many Spider runs are made.
    #[must_use]
    pub fn runs_made(&self) -> usize {
        match self {
            Playing::Spider(spider) => spider.runs_made(),
            _ => 0,
        }
    }

    /// How many cards Klondike turns at a time, 1 for the others.
    #[must_use]
    pub fn drawn(&self) -> usize {
        match self {
            Playing::Klondike(klondike) => klondike.options().draw.cards(),
            _ => 1,
        }
    }
}

/// A game, how it was dealt, and its history.
#[derive(Clone, Debug)]
pub struct Session {
    deal: Deal,
    game: Playing,
    history: History,
}

impl Session {
    /// The game `deal` makes, or `None` for a FreeCell number out of
    /// range.
    #[must_use]
    pub fn new(deal: Deal) -> Option<Session> {
        Some(Session { deal, game: deal.start()?, history: History::new() })
    }

    /// A session of a game set up by hand.
    #[cfg(test)]
    pub(crate) fn from_game(deal: Deal, game: Playing) -> Session {
        Session { deal, game, history: History::new() }
    }

    /// The game `deal` makes with `done` played and `undone` waiting to
    /// be redone, or `None` when a move is not legal there: a file that
    /// does not belong to these rules.
    #[must_use]
    pub fn replay(deal: Deal, done: &[Move], undone: &[Move]) -> Option<Session> {
        let mut session = Session::new(deal)?;
        for &mv in done {
            session.play(mv).then_some(())?;
        }
        // Undoing the moves last to first leaves the first of them the one
        // that redo does next.
        for &mv in undone {
            session.play(mv).then_some(())?;
        }
        for _ in undone {
            session.undo()?;
        }
        Some(session)
    }

    /// How the game was dealt.
    #[must_use]
    pub fn deal(&self) -> &Deal {
        &self.deal
    }

    /// The game.
    #[must_use]
    pub fn game(&self) -> &Playing {
        &self.game
    }

    /// The piles.
    #[must_use]
    pub fn table(&self) -> &Table {
        self.game.table()
    }

    /// Does `mv` if it is legal; whether it was.
    pub fn play(&mut self, mv: Move) -> bool {
        each!(&mut self.game, game => self.history.play(game, mv).is_ok())
    }

    /// Takes back the last move.
    pub fn undo(&mut self) -> Option<Move> {
        each!(&mut self.game, game => self.history.undo(game))
    }

    /// Does again the last move taken back.
    pub fn redo(&mut self) -> Option<Move> {
        each!(&mut self.game, game => self.history.redo(game))
    }

    /// Whether there is a move to take back.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Whether there is a move to do again.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// The moves done, the first first.
    #[must_use]
    pub fn done_moves(&self) -> Vec<Move> {
        self.history.moves().collect()
    }

    /// The moves that redo would do, the next first.
    #[must_use]
    pub fn redoable_moves(&self) -> Vec<Move> {
        self.history.redoable().collect()
    }

    /// The move to suggest, from a search of no more than `budget`
    /// positions.
    #[must_use]
    pub fn hint(&self, budget: usize) -> Option<Move> {
        each!(&self.game, game => solver::hint(game, budget))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::PileKind;

    const KLONDIKE: Deal = Deal::Klondike {
        seed: 9,
        options: Options { draw: Draw::Three, scoring: Scoring::Standard },
    };

    fn random_session(deal: Deal, moves: usize) -> Session {
        let mut session = Session::new(deal).unwrap();
        for step in 0..moves {
            let legal = session.game().legal_moves();
            let Some(&mv) = legal.get(step.wrapping_mul(7919) % legal.len().max(1)) else {
                break;
            };
            assert!(session.play(mv));
        }
        session
    }

    #[test]
    fn a_deal_names_its_kind_and_the_statistics_it_counts_under() {
        assert_eq!(KLONDIKE.kind(), Kind::Klondike);
        assert_eq!(KLONDIKE.stat_key(), "klondike-draw3-standard");
        assert_eq!(Deal::Spider { seed: 1, suits: SuitCount::Two }.stat_key(), "spider-2");
        assert_eq!(Deal::FreeCell { number: 5, cells: 3 }.stat_key(), "freecell-3");
        assert_eq!(Deal::TriPeaks { seed: 1, wrap: true }.stat_key(), "tripeaks-wrap");
        assert_eq!(Deal::TriPeaks { seed: 1, wrap: false }.stat_key(), "tripeaks-nowrap");
        assert_eq!(Deal::Pyramid { seed: 1, passes: Passes::Three }.stat_key(), "pyramid-3");
        assert_eq!(Deal::Pyramid { seed: 1, passes: Passes::One }.stat_key(), "pyramid-1");
        assert_eq!(
            Deal::Pyramid { seed: 1, passes: Passes::Unlimited }.stat_key(),
            "pyramid-unlimited"
        );
    }

    #[test]
    fn a_freecell_number_out_of_range_deals_no_game() {
        assert!(Session::new(Deal::FreeCell { number: 0, cells: 4 }).is_none());
        assert!(Session::new(Deal::FreeCell { number: 1, cells: 4 }).is_some());
    }

    #[test]
    fn replaying_the_moves_gives_the_same_table_score_moves_and_redo_list() {
        for deal in [
            KLONDIKE,
            Deal::Spider { seed: 3, suits: SuitCount::Two },
            Deal::FreeCell { number: 77, cells: 4 },
            Deal::TriPeaks { seed: 5, wrap: true },
            Deal::Pyramid { seed: 5, passes: Passes::Three },
        ] {
            let mut session = random_session(deal, 40);
            session.undo();
            session.undo();
            let again =
                Session::replay(deal, &session.done_moves(), &session.redoable_moves()).unwrap();
            assert_eq!(again.table(), session.table());
            assert_eq!(again.game().score(), session.game().score());
            assert_eq!(again.game().moves_made(), session.game().moves_made());
            assert_eq!(again.redoable_moves(), session.redoable_moves());
            assert_eq!(again.done_moves(), session.done_moves());
        }
    }

    #[test]
    fn a_saved_game_that_does_not_fit_the_rules_is_refused() {
        let column = |number| PileId::new(PileKind::Column, number);
        let bad = [Move::Pair { a: column(0), b: column(1) }];
        assert!(Session::replay(KLONDIKE, &bad, &[]).is_none());
    }

    #[test]
    fn undo_and_redo_go_through_the_session() {
        let mut session = Session::new(KLONDIKE).unwrap();
        assert!(session.play(Move::Stock));
        assert!(session.can_undo() && !session.can_redo());
        assert_eq!(session.undo(), Some(Move::Stock));
        assert!(session.can_redo());
        assert_eq!(session.redo(), Some(Move::Stock));
        assert_eq!(session.game().moves_made(), 1);
    }
}
