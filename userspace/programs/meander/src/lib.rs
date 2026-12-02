// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Meander's game core and window drawing: everything the program's
//! window loop calls, with nothing in it that needs a desktop to run.
//!
//! - [`desktop`] holds what the window's events do to the game, the
//!   records saved after them and the tree the screen reader reads.
//! - [`game`] holds the rules: the board, the snake, the food, the turn
//!   queue, score and speed steps. [`mazes`] reads the ten levels.
//! - [`play`] holds what happens between games: the menu, pausing, the
//!   clock that says when the next move is due, and a maze run's tries.
//! - [`records`] holds the best scores and the last choices, saved
//!   through `game_kit::scores`.
//! - [`said`] holds the words the screen reader is told.
//! - [`look`] holds the colors of each scheme and [`paint`] draws the
//!   window's content with them, returning the rectangles it changed.
//!
//! When the window shows something wrong, `paint` is where to look; when
//! a game plays wrong, look at `game` first, then at `play` for what
//! the keys and the clock did around it. Every module has unit tests
//! that run on the host in milliseconds.

#![forbid(unsafe_code)]

pub mod desktop;
pub mod game;
pub mod look;
pub mod mazes;
pub mod paint;
pub mod play;
pub mod records;
pub mod said;
