// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game under way, as it is kept.

use dukui::prelude::*;

use super::shelf;
use crate::rules::{Choice, Game, Status};

/// The game under way, if there is one.
#[derive(Stored, Clone, Debug, Default, PartialEq, Eq)]
#[stored(name = "under-way", at_most = 1 << 20, check = UnderWay::is_sound)]
pub struct UnderWay {
    /// A game that is not over.
    pub game: Option<Game>,
    /// The person's own wall that it is played with, by the name of its file.
    pub wall: Option<String>,
}

impl UnderWay {
    /// What is kept of `game`, played with the person's own `wall`: nothing
    /// is under way once it is over.
    #[must_use]
    pub fn of(game: &Game, wall: Option<&str>) -> UnderWay {
        if matches!(game.status(), Status::Over(_)) {
            return UnderWay::default();
        }
        UnderWay { game: Some(game.clone()), wall: wall.map(str::to_owned) }
    }

    /// Whether the game can go on: the file may have been edited.
    fn is_sound(&self) -> bool {
        let is_wall = |game: &Game| matches!(game.choice(), Choice::Wall { .. });
        self.game.as_ref().is_none_or(|game| !matches!(game.status(), Status::Over(_)))
            && self.wall.as_deref().is_none_or(shelf::is_id)
            && (self.wall.is_none() || self.game.as_ref().is_some_and(is_wall))
    }
}
