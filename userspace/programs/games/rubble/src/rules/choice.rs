// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person chooses before a game.

use dukui::CommandArg;
use serde::{Deserialize, Serialize};

use crate::walls::Wall;

/// How fast the ball is at first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum Speed {
    /// 300 units a second.
    Relaxed,
    /// 380 units a second.
    Normal,
    /// 460 units a second.
    Fast,
}

impl Speed {
    /// All three, the slowest first.
    pub const ALL: [Speed; 3] = [Speed::Relaxed, Speed::Normal, Speed::Fast];

    /// Units a second.
    #[must_use]
    pub fn units(self) -> i32 {
        match self {
            Speed::Relaxed => 300,
            Speed::Normal => 380,
            Speed::Fast => 460,
        }
    }
}

/// A way to play.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
    /// The journey, from the level of this number on.
    Journey {
        /// From 1 to [`crate::levels::COUNT`].
        level: u8,
        /// The ball's speed.
        speed: Speed,
    },
    /// One level of the journey and nothing after it.
    Level {
        /// From 1 to [`crate::levels::COUNT`].
        number: u8,
        /// The ball's speed.
        speed: Speed,
    },
    /// A wall that a person made.
    Wall {
        /// The wall, which has no [`crate::walls::faults`].
        wall: Box<Wall>,
        /// The ball's speed.
        speed: Speed,
    },
}

impl Choice {
    /// The ball's speed.
    #[must_use]
    pub fn speed(&self) -> Speed {
        match self {
            Choice::Journey { speed, .. }
            | Choice::Level { speed, .. }
            | Choice::Wall { speed, .. } => *speed,
        }
    }
}
