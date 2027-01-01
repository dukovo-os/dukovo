// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Help with playing: what a person may turn on to make a game easier. A
//! game that ever had help, or a move of an AI client, keeps a mark that
//! can't be taken off, and its result is listed apart.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// What the person has turned on. The default is no help.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Help {
    /// The share of the game's speed the snake goes at, in percent, within
    /// [`Help::SPEEDS`].
    pub speed: u8,
    /// The tries each maze has, within [`Help::TRIES`].
    pub tries: u8,
    /// Whether the sides of a walled garden lead round. Hedges, stones and
    /// water stay, in a maze too.
    pub no_edges: bool,
    /// Whether the snake holds for a second of moves before the move that
    /// would end it.
    pub stop_before_crash: bool,
}

impl Default for Help {
    fn default() -> Help {
        Help {
            speed: *Help::SPEEDS.end(),
            tries: *Help::TRIES.start(),
            no_edges: false,
            stop_before_crash: false,
        }
    }
}

impl Help {
    /// The speeds that can be chosen, in percent.
    pub const SPEEDS: RangeInclusive<u8> = 60..=100;
    /// The tries a maze can have.
    pub const TRIES: RangeInclusive<u8> = 3..=9;

    /// Whether anything makes the game easier.
    #[must_use]
    pub fn is_help(self) -> bool {
        self != Help::default()
    }

    /// The nearest help there is: the numbers may come from a file somebody
    /// edited.
    #[must_use]
    pub fn within_bounds(self) -> Help {
        Help {
            speed: self.speed.clamp(*Help::SPEEDS.start(), *Help::SPEEDS.end()),
            tries: self.tries.clamp(*Help::TRIES.start(), *Help::TRIES.end()),
            ..self
        }
    }
}
