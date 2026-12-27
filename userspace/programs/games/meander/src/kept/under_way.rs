// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game under way, as it is kept.

use std::path::Path;

use dukui::prelude::*;
use dukui::stored;

use crate::rules::{Choice, Game, Status};

/// The game under way, if there is one.
#[derive(Stored, Clone, Debug, Default, PartialEq, Eq)]
#[stored(name = "under-way", at_most = 1 << 20, check = UnderWay::is_sound)]
pub struct UnderWay {
    /// A game for one that is not over.
    pub game: Option<Game>,
}

impl UnderWay {
    /// What is kept of `game`: nothing is under way once it is over. A game
    /// for two is never kept, and leaves what is.
    #[must_use]
    pub fn of(game: &Game) -> Option<UnderWay> {
        let kept = UnderWay { game: Some(game.clone()) };
        let goes_on = !matches!(game.status(), Status::Over(_));
        (game.choice() != Choice::Two).then(|| if goes_on { kept } else { UnderWay::default() })
    }

    /// The game that `folder` holds, if it can be read.
    #[must_use]
    pub fn read(folder: &Path) -> Option<Game> {
        stored::read::<UnderWay>(folder).ok()?.value?.game
    }

    /// Whether the game can go on: the file may have been edited.
    fn is_sound(&self) -> bool {
        self.game.as_ref().is_none_or(|game| {
            game.choice() != Choice::Two && !matches!(game.status(), Status::Over(_))
        })
    }
}
