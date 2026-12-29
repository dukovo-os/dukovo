// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The games under way, as they are kept: one of each solitaire.

use dukui::prelude::*;
use serde::{Deserialize, Serialize};

use crate::rules::{Deal, History, KINDS, Kind};

/// A game with what the rules don't know of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    /// The deal, the moves and the moment at hand.
    pub history: History,
    /// How long it was played, in milliseconds.
    pub played_ms: u64,
    /// The day whose deal it is, if it is one of those.
    pub day: Option<Date>,
}

impl Game {
    /// The game of `deal`, just dealt; none for a number the solitaire does
    /// not deal.
    #[must_use]
    pub fn new(deal: Deal, day: Option<Date>) -> Option<Game> {
        Some(Game { history: History::new(deal)?, played_ms: 0, day })
    }

    /// The solitaire.
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.history.deal().choice.kind()
    }

    /// Whether a move was made, so that it is worth going on with.
    #[must_use]
    pub fn has_begun(&self) -> bool {
        !self.history.moves().is_empty()
    }

    /// Whether it is won at the moment at hand.
    #[must_use]
    pub fn is_won(&self) -> bool {
        self.history.table().won()
    }
}

/// The games under way.
#[derive(Stored, Clone, Debug, Default, PartialEq, Eq)]
#[stored(name = "under-way", at_most = 2 << 20, check = UnderWay::is_sound)]
pub struct UnderWay {
    /// At most one of each solitaire, none of them won.
    pub games: Vec<Game>,
}

impl UnderWay {
    /// Whether each can go on: the file may have been edited.
    fn is_sound(&self) -> bool {
        let of = |kind: Kind| self.games.iter().filter(|game| game.kind() == kind).count();
        KINDS.into_iter().all(|kind| of(kind) <= 1) && self.games.iter().all(|game| !game.is_won())
    }
}
