// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game: the board, the snakes, the berries, scores and what happens
//! next. No window, no clock and no randomness but a [`dukui::Random`], and
//! whole numbers only, so the same choice, seed and turns give the same game
//! on every computer, also when it is kept half way.
//!
//! A [`Game`] takes turns ([`Game::turn`]) and moves once at a time
//! ([`Game::step`]), which answers with every [`Event`] of the move. How long
//! to wait for the next move is [`Game::moves_a_second`]. What a person may
//! see is [`seen::Seen`], and nothing else comes out of the game.
//!
//! # Where the design leaves a choice open
//!
//! - A turn straight back is refused, and so is a third waiting turn. On a
//!   bridge and on a turnstile the snake goes straight on and a waiting turn
//!   waits for the next cell.
//! - A bridge has a deck along it and a way under it across it. Each takes
//!   one body at a time, so a body on a bridge is passed under once.
//! - A turnstile is entered only the way it points. A lamp stands in the way
//!   like a post.
//! - The golden berry comes in Classic and in today's garden, not in mazes
//!   or for two.
//! - Mazes are played at the speed the person chose, two players at Normal.
//!   The speed goes by the berries of the board at hand, for two by the
//!   snake that ate more.
//! - Each maze has 3 tries. After a lost one the snake is 4 long at the
//!   start again, and berries, gates and points stay. The 500 points for
//!   all mazes go to a game that began at the first.
//! - The last chance of a game's end is the latest move at which the snake
//!   could have gone a way from which it reaches its own tail, or one with
//!   room for twice its length.
//! - Help's "no edges" opens the sides of every one-player board, a maze's
//!   too; hedges, stones and water stay. Tries count in mazes alone. A game
//!   for two takes no help.
//! - A snake that stops before a crash holds once for each crash that
//!   threatens, for the moves of a second, rounded up. A turn that still
//!   leads into something does not start the second again, and the golden
//!   berry waits while the snake holds.
//! - Today's garden takes everything from the day and not from the seed.
//! - Two players play until one has won 2 rounds. A round in which both
//!   lose counts for neither. The first turn of either starts both.
//! - In a night maze the whole garden shows until the first turn or
//!   [`Game::darken`]. The snake is always seen, and light reaches a cell
//!   within 7 cells of the head, of a lamp or of the berry as the crow
//!   flies. After the game everything is seen.
//!
//! When a game goes wrong, keep it (it is its whole state) and step it in a
//! test.

mod berry;
mod board;
mod choice;
mod end;
mod game;
mod help;
pub mod seen;
mod snake;

#[cfg(test)]
mod tests;

pub use board::{Axis, Cell, Direction, Tile};
pub use choice::{BoardSize, Choice, Edges, Speed};
pub use end::{Crash, Ending, Hit, Way};
pub use game::{Event, Events, GLIMPSE, Game, MADE_UP_DAYS, Status, Turned};
pub use help::Help;
pub use snake::Player;

pub(crate) use board::Board;
pub(crate) use choice::{ROUND_BERRIES, ROUNDS_TO_WIN};
pub(crate) use end::MOVES_KEPT;
pub(crate) use snake::Snake;
