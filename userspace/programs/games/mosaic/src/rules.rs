// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game: the board, its mines, presses, flags and what happens next. No
//! window, no clock and no randomness but a [`dukui::Random`], and whole
//! numbers only, so the same board number and presses give the same game on
//! every computer, also when it is kept half way.
//!
//! A [`Game`] takes presses ([`Game::open`], [`Game::flag`]), which answer
//! with every [`Event`] they bring. The clock is a number the caller adds to
//! ([`Game::add_time`]). What a person may see is [`seen::Seen`], and nothing
//! else comes out of the game: a game holds its mines, so whatever is drawn,
//! spoken or told to an AI client is made from `Seen` alone.
//!
//! # Where the design leaves a choice open
//!
//! - The mines are laid at the first press, from the board's number and the
//!   tile pressed, and keep that tile and those around it free.
//! - A board that is never a guess can be cleared from the first press by the
//!   rules of [`crate::solver::Rule`] alone, without trying every way the
//!   mines can lie, so that a reason can always be told. It is laid by
//!   chance, solved, and where the solver is stuck, mined anew there and
//!   solved again. The work is counted in steps. Should the budget end, the
//!   mines are laid anywhere and the board is an [`Kind::Any`] board, which
//!   [`seen::Seen::kind`] then says; no board of the sizes has been seen to
//!   come to that.
//! - A day's board is laid from the day alone, so it is the same for
//!   everybody. It begins with a clearing open, at a tile the day draws, and
//!   its clock runs from the person's first press.
//! - A press that hits a mine opens nothing, also a press on a number that
//!   would have opened other tiles with it. The board stays as it stood
//!   before that press, which is what "Why?" looks at.
//! - "Go on anyway" marks the mine pressed with a flag that can't be taken
//!   off.
//! - "This board again" starts with the clearing of the first press open.
//! - Presses used are those that changed the board: an open, a press on a
//!   number that opened something, a flag set or taken off. Presses needed
//!   are the fewest opens that clear the board from where it began.
//! - A won board shows its mines as flags.
//!
//! When a game goes wrong, keep it (it is its whole state) and press it in a
//! test.

mod board;
mod game;
mod lay;
pub mod seen;
mod why;

#[cfg(test)]
pub(crate) mod tests;

pub use board::{Cell, Grid, Kind, Size};
pub use game::{Event, Events, Game, Status};
pub use why::{Reason, Why};
