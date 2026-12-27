// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game on the table: what is seen of it, what the person holds, and how
//! far a deal or a win has got.

use std::sync::Arc;

use super::table::places::Spot;
use crate::kept::Game;
use crate::rules::{Move, Pile, Seen};
use crate::solver::Winnable;

/// The steps of a win's show, and the time of each: 1.6 seconds in all.
pub(super) const WIN_STEPS: u32 = 64;
pub(super) const WIN_STEP_MS: u64 = 25;

/// How cards in the hand are moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum With {
    /// The pointer, which has them with it.
    Pointer,
    /// The keyboard, or one click after another.
    Keys,
}

/// Cards that were taken up.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Hand {
    pub(super) spot: Spot,
    pub(super) with: With,
    /// The piles that take them.
    pub(super) drops: Vec<Pile>,
    /// The one of those they are over now.
    pub(super) over: Option<Pile>,
}

/// How far a deal is that comes onto the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dealt {
    /// Every card is where they are dealt from.
    Stacked,
    /// One card after the other flies to its place.
    Flies,
}

/// Whether the game can still be won, as far as is known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Stands {
    /// Nothing says it can't.
    #[default]
    Open,
    /// It can't, and the last moment from which it could is looked for.
    Looking,
    /// It can't. This is the last moment found to win from, if one was.
    Lost(Option<Winnable>),
}

/// The game on the table.
#[derive(Clone, Debug)]
pub(super) struct Played {
    /// Another number is another game.
    pub(super) number: u64,
    pub(super) game: Arc<Game>,
    pub(super) seen: Seen,
    /// The number of each card, by which it stays the same on the table.
    pub(super) numbers: Vec<Vec<u8>>,
    /// The piles that got cards last, which are drawn over the others.
    pub(super) above: Vec<Pile>,
    /// How far a new deal is; none once it lies.
    pub(super) dealt: Option<Dealt>,
    /// How many steps of a win's show are done; none before and after it.
    pub(super) show: Option<u32>,
    /// Where the pointer went down, until it is let go.
    pub(super) pressed: Option<Spot>,
    pub(super) hand: Option<Hand>,
    /// Where the keyboard is, and whether it was used last.
    pub(super) cursor: Option<Spot>,
    pub(super) by_keys: bool,
    /// What the pointer is over.
    pub(super) hover: Option<Spot>,
    /// The move the solver shows.
    pub(super) hint: Option<Move>,
    /// Whether the piles that take what is at this place are ringed.
    pub(super) shows: Option<Spot>,
    pub(super) stands: Stands,
    /// The moment that `stands` is about.
    pub(super) stands_at: usize,
    /// Whether it was won and counted. It can be looked back on and played
    /// on from there, but does not end again.
    pub(super) has_ended: bool,
    /// Whether the person read that the game is lost and plays on.
    pub(super) plays_on: bool,
    /// Whether the way back is open.
    pub(super) way_back: bool,
    /// Whether the game finishes by itself now.
    pub(super) finishes: bool,
}

impl Played {
    /// `game` as it lies.
    pub(super) fn new(number: u64, game: Arc<Game>) -> Played {
        Played {
            number,
            seen: game.history.seen(),
            numbers: game.history.numbers(),
            game,
            above: Vec::new(),
            dealt: None,
            show: None,
            pressed: None,
            hand: None,
            cursor: None,
            by_keys: false,
            hover: None,
            hint: None,
            shows: None,
            stands: Stands::Open,
            stands_at: 0,
            has_ended: false,
            plays_on: false,
            way_back: false,
            finishes: false,
        }
    }

    /// Takes `game` as this one after a move or at another moment.
    pub(super) fn take(&mut self, game: Arc<Game>) {
        let numbers = game.history.numbers();
        self.seen = game.history.seen();
        let gained =
            |(before, now): (&Vec<u8>, &Vec<u8>)| now.iter().any(|number| !before.contains(number));
        let piles = self.numbers.iter().zip(&numbers).map(gained).zip(&self.seen.piles);
        self.above = piles.filter(|(gained, _)| *gained).map(|(_, seen)| seen.pile).collect();
        (self.numbers, self.game) = (numbers, game);
        (self.hand, self.hint, self.shows, self.pressed) = (None, None, None, None);
        // The place of the keyboard may have fewer cards now, or none.
        if let Some(spot) = &mut self.cursor {
            let shown = self.seen.pile(spot.pile).map_or(0, |seen| seen.cards.len());
            spot.count = if spot.pile == Pile::Stock {
                u8::from(self.seen.pile(Pile::Stock).is_some_and(|stock| stock.hidden > 0))
            } else {
                spot.count.clamp(shown.min(1) as u8, shown as u8)
            };
        }
    }

    /// Whether the person can play now.
    pub(super) fn is_on(&self) -> bool {
        !self.seen.won
    }

    /// Whether the plate at the bottom says that the game is lost.
    pub(super) fn says_lost(&self) -> bool {
        self.stands != Stands::Open && !self.plays_on
    }

    /// Whether the plate of a won game shows.
    pub(super) fn says_won(&self) -> bool {
        self.seen.won && self.show.is_none() && !self.way_back
    }
}
