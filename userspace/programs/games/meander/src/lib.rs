// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Meander: a snake in a garden. The rules are in [`rules`] and the mazes
//! in [`mazes`]; what stays on the disk is in [`kept`], and the words for
//! a game in [`say`]. [`launch`] opens the window, in which `draw` paints
//! the garden and `world` plays, and [`text`] is the game in a terminal.

#![forbid(unsafe_code)]

mod app;
mod draw;
pub mod kept;
pub mod mazes;
pub mod preferences;
pub mod rules;
pub mod say;
pub mod text;
mod world;

pub use app::launch;
