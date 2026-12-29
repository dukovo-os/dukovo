// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Help with playing: what a person may turn on to make a game easier. A
//! game that ever had help keeps a mark that can't be taken off, and its
//! result is listed apart.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// What the person has turned on. The default is no help.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Help {
    /// The share of its speed the game goes at, in percent, within
    /// [`Help::SPEEDS`]. The ship keeps its own speed.
    pub speed: u8,
    /// The ships a game begins with, within [`Help::SHIPS`].
    pub ships: u8,
    /// Whether the ship fires by itself when something is ahead of it.
    pub fire_by_itself: bool,
    /// Whether nothing can hit the ship.
    pub nothing_hits: bool,
}

impl Default for Help {
    fn default() -> Help {
        Help {
            speed: *Help::SPEEDS.end(),
            ships: *Help::SHIPS.start(),
            fire_by_itself: false,
            nothing_hits: false,
        }
    }
}

impl Help {
    /// The speeds that can be chosen, in percent.
    pub const SPEEDS: RangeInclusive<u8> = 60..=100;
    /// The ships a game can begin with.
    pub const SHIPS: RangeInclusive<u8> = 3..=9;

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
            ships: self.ships.clamp(*Help::SHIPS.start(), *Help::SHIPS.end()),
            ..self
        }
    }
}
