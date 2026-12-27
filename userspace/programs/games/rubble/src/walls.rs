// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A wall as it is kept: in a `.rubble` file, which may be a stranger's, and
//! on the builder's page.
//!
//! [`read`] reads a file and [`Wall::text`] writes one; what a file looks
//! like is told at [`read`]. [`faults`] says why a wall can't be played, and
//! a [`Draft`] is a wall that somebody builds, with a way back.
//!
//! `cells`, `wall` and `faults` name nothing else of the game, so that the
//! fuzz target `rubble-wall` takes in these files alone.

mod cells;
mod draft;
mod faults;
mod wall;

#[cfg(test)]
mod tests;

pub use cells::{CELLS, COLUMNS, Cell, Cells, ROWS};
pub use draft::Draft;
pub use faults::{Fault, FaultKind, faults, held};
pub use wall::{MOST_BYTES, Material, NAME_LETTERS, Place, Wall, WallError, Wrong, read};
