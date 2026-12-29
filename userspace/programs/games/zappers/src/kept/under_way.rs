// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game under way, as it is kept.

use dukui::prelude::*;

use crate::rules::{Game, Status};

/// The game under way, if there is one.
#[derive(Stored, Clone, Debug, Default, PartialEq, Eq)]
#[stored(name = "under-way", at_most = 1 << 20, check = UnderWay::is_sound)]
pub struct UnderWay {
    /// A game that is not over.
    pub game: Option<Game>,
}

impl UnderWay {
    /// What is kept of `game`: nothing is under way once it is over.
    #[must_use]
    pub fn of(game: &Game) -> UnderWay {
        let goes_on = !matches!(game.status(), Status::Over(_));
        UnderWay { game: goes_on.then(|| game.clone()) }
    }

    /// Whether the game can go on: the file may have been edited.
    fn is_sound(&self) -> bool {
        self.game.as_ref().is_none_or(|game| !matches!(game.status(), Status::Over(_)))
    }
}
