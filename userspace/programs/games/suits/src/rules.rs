// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The five solitaires: cards, piles, moves and points. No window, no clock
//! and no randomness but a [`dukui::Random`], so the same [`Deal`] and moves
//! give the same table on every computer.
//!
//! A [`Table`] is the cards of one deal as they lie. It lists the moves
//! allowed now ([`Table::moves`]), says why another is not
//! ([`Table::why_not`]) and plays one ([`Table::play`]), which answers with
//! every [`Event`]. The five share the table, the history and what is seen,
//! and each has a file of its own for its deal, what it allows and what a
//! move does. The set is closed, so which file is asked is a `match` on
//! [`Kind`] and not a trait: a table stays a plain value that is copied,
//! compared and searched. What a person may see is [`Seen`], and no card
//! comes out of a table otherwise.
//!
//! A game under way is a [`History`]: the deal and the moves, with every
//! moment of them to go back to.
//!
//! # Where the design leaves a choice open
//!
//! - FreeCell's deal `n`, from 1 to [`FREECELL_DEALS`], is a numbering of
//!   our own: the 52 cards, by suit (spades, hearts, diamonds, clubs) and
//!   from ace to king, shuffled with `Random::from_seed(n)` and dealt from the
//!   last card, one to each of the eight columns in turn. The other four
//!   solitaires take their number the same way, each with its own layout.
//! - Klondike's foundations and FreeCell's stand by suit, in the order
//!   spades, hearts, diamonds, clubs. A card comes back from a foundation in
//!   Klondike alone.
//! - Klondike's standard points: 10 for a card to a foundation, 5 from the
//!   turned cards to a column, 5 for a card turned up in a column, 15 off for
//!   a card back from a foundation, and 100 off (20 when three are turned)
//!   each time the turned cards become the stock again; never below 0.
//! - Spider and FreeCell have no points and count moves alone.
//! - TriPeaks gives 1, 2, 3 and so on for the cards of a run, which a turn of
//!   the stock ends, 15 for the top of a peak and 30 more for the third.
//! - Pyramid gives 5 for each pair or king taken, 25 for each row cleared and
//!   500 for the pyramid. Three passes are two returns of the stock.
//! - Every turn of the stock and every dealt row is one move.
//! - A table is open, and finishes by itself, in Klondike when no card in a
//!   column is face down (and, when three are turned, at most one card is in
//!   the stock and waste, so that what is finished never hangs on their
//!   order), in FreeCell when the foundations alone can take every card, and
//!   in Spider when every card is dealt, face up, and joining runs of a suit
//!   finishes. TriPeaks and Pyramid are choices to the end.
//! - No move is left ([`Table::stuck`]) when nothing but turning the stock
//!   round, taking a card back from a foundation and putting it there again,
//!   and moving cards to a place they can go straight back from can be done.
//!
//! When a game goes wrong, keep it: its deal and moves play it again in a
//! test.

mod card;
mod choice;
mod event;
mod freecell;
mod history;
mod klondike;
mod pile;
mod pyramid;
mod seen;
mod spider;
mod table;
mod tripeaks;

#[cfg(test)]
pub(crate) mod tests;

pub use card::{ACE, Card, KING, SUITS, Suit};
pub use choice::{Cells, Choice, Deal, Draw, FREECELL_DEALS, KINDS, Kind, Passes, SpiderSuits};
pub use event::{Event, Events, Refusal};
pub use history::{History, MOST_MOVES};
pub use pile::{Move, Pile};
pub use seen::{Seen, SeenPile};
pub use table::Table;

pub(crate) use klondike::fits as klondike_fits;
pub(crate) use pyramid::covers as pyramid_covers;
pub(crate) use spider::fits as spider_fits;
pub(crate) use tripeaks::covers as tripeaks_covers;
