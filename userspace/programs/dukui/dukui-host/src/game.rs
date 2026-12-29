// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the bar under which a game is previewed and the game's loop tell each
//! other.

use dukui_platform::{Rect, WindowId};
use serde::{Deserialize, Serialize};

/// What the bar has the loop of the game do that shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Plays {
    /// It goes on, from the frame that shows, or is held at it.
    On(bool),
    /// It is held, and the next frame shows.
    Next,
    /// It is held, and the frame before the one that shows shows.
    Before,
    /// It is held, and the frame of this number shows, or the nearest that is
    /// kept.
    At(u64),
    /// So many percent of the time pass for it.
    Speed(u32),
    /// It begins again, from the input its view gives it now.
    Again,
}

/// A game that an app shows, as it is with the frame that shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Game {
    /// Whether it goes on by itself.
    pub plays: bool,
    /// How much of the time passes for it, in percent.
    pub speed: u32,
    /// The number of the frame that shows. The game's first is 1.
    pub frame: u64,
    /// The first that is kept.
    pub first: u64,
    /// The last it drew.
    pub last: u64,
    /// How long the frame took when it was drawn, in microseconds: the loop's
    /// work and the drawing of its window.
    pub took: u64,
    /// The window it is in.
    pub window: WindowId,
    /// What was drawn again of the window for it, in the window's pixels.
    pub parts: Vec<Rect>,
    /// How much of the window that is, from 0 to 1.
    pub share: f64,
    /// The number its chance is made from, if its input shows one.
    pub seed: Option<String>,
}
