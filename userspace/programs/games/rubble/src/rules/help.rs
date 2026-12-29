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
    /// The share of its speed the ball flies at, in percent, within
    /// [`Help::SPEEDS`].
    pub speed: u8,
    /// The lives a game begins with, within [`Help::LIVES`].
    pub lives: u8,
    /// Whether the ball bounces off the ground, so that none is ever lost.
    pub solid_ground: bool,
    /// Whether the paddle is half again as wide.
    pub wide_paddle: bool,
}

impl Default for Help {
    fn default() -> Help {
        Help {
            speed: *Help::SPEEDS.end(),
            lives: *Help::LIVES.start(),
            solid_ground: false,
            wide_paddle: false,
        }
    }
}

impl Help {
    /// The speeds that can be chosen, in percent.
    pub const SPEEDS: RangeInclusive<u8> = 60..=100;
    /// The lives a game can begin with.
    pub const LIVES: RangeInclusive<u8> = 3..=9;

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
            lives: self.lives.clamp(*Help::LIVES.start(), *Help::LIVES.end()),
            ..self
        }
    }
}
