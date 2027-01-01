// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The board under way, as it is kept.

use std::path::Path;

use dukui::prelude::*;
use dukui::stored;

use crate::rules::Game;

/// The board under way, if there is one.
#[derive(Stored, Clone, Debug, Default, PartialEq, Eq)]
#[stored(name = "under-way", at_most = 1 << 20, check = UnderWay::is_sound)]
pub struct UnderWay {
    /// A board that is not over.
    pub game: Option<Game>,
}

impl UnderWay {
    /// What is kept of `game`: nothing is under way once it is over.
    #[must_use]
    pub fn of(game: &Game) -> UnderWay {
        UnderWay { game: game.is_under_way().then(|| game.clone()) }
    }

    /// The board that `folder` holds, if it can be read.
    #[must_use]
    pub fn read(folder: &Path) -> Option<Game> {
        stored::read::<UnderWay>(folder).ok()?.value?.game
    }

    /// Whether the game can go on: the file may have been edited.
    fn is_sound(&self) -> bool {
        self.game.as_ref().is_none_or(Game::is_under_way)
    }
}
