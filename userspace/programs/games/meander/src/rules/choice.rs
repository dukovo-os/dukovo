// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person chooses before a game, and the numbers that follow from
//! it: the board, the speed and the points.

use dukui::CommandArg;
use dukui::time::Date;
use serde::{Deserialize, Serialize};

/// The points of a berry.
pub(crate) const BERRY: u32 = 10;
/// The points of a golden berry as it comes and as it goes.
pub(crate) const GOLDEN_MOST: u32 = 50;
pub(crate) const GOLDEN_LEAST: u32 = 10;
/// A golden berry comes after every so many berries.
pub(crate) const GOLDEN_EVERY: u32 = 5;
/// How long a golden berry stays, in seconds of moves.
pub(crate) const GOLDEN_SECONDS: u32 = 8;
/// The snake is a step faster after every so many berries.
pub(crate) const FASTER_EVERY: u32 = 5;
/// The berries that clear a maze.
pub(crate) const MAZE_BERRIES: u32 = 12;
/// The points for clearing a maze, times its number.
pub(crate) const MAZE_POINTS: u32 = 50;
/// The points for clearing all mazes in one game.
pub(crate) const ALL_MAZES_POINTS: u32 = 500;
/// The berries that win a round for two.
pub(crate) const ROUND_BERRIES: u32 = 15;
/// The rounds that win a game for two.
pub(crate) const ROUNDS_TO_WIN: u8 = 2;

/// How large the garden of Classic is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum BoardSize {
    /// 20 by 14 cells.
    Small,
    /// 28 by 20 cells.
    Medium,
    /// 40 by 28 cells.
    Large,
}

impl BoardSize {
    /// The columns and rows.
    #[must_use]
    pub fn cells(self) -> (u8, u8) {
        match self {
            BoardSize::Small => (20, 14),
            BoardSize::Medium => (28, 20),
            BoardSize::Large => (40, 28),
        }
    }
}

/// What the sides of the garden are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum Edges {
    /// A hedge all round.
    Walls,
    /// Leaving one side comes back at the other.
    WrapAround,
}

/// How fast the snake is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum Speed {
    /// 6 to 10 moves a second.
    Relaxed,
    /// 9 to 15 moves a second.
    Normal,
    /// 13 to 20 moves a second.
    Fast,
}

impl Speed {
    /// Whole moves a second after `eaten` berries.
    pub(crate) fn moves(self, eaten: u32) -> u32 {
        let (slowest, fastest) = match self {
            Speed::Relaxed => (6, 10),
            Speed::Normal => (9, 15),
            Speed::Fast => (13, 20),
        };
        fastest.min(slowest + eaten / FASTER_EVERY)
    }
}

/// A way to play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
    /// One garden, as long as the snake lasts.
    Classic {
        /// The garden's size.
        size: BoardSize,
        /// Its sides.
        edges: Edges,
        /// The snake's speed.
        speed: Speed,
    },
    /// The mazes, from the one of this number on.
    Maze {
        /// From 1 to [`crate::mazes::COUNT`].
        number: u8,
        /// The snake's speed.
        speed: Speed,
    },
    /// The garden everybody has on this day.
    Today {
        /// The person's calendar day.
        day: Date,
    },
    /// Two snakes at one keyboard.
    Two,
}
