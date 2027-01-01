// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rubble Rebound: a ball, a paddle and walls that stand on something. The
//! rules are in [`rules`], a wall and its file in [`walls`] and the journey's
//! in [`levels`]; what stays on the disk is in [`kept`]. [`launch`] opens the
//! window, in which `draw` paints the field and `world` plays.

#![forbid(unsafe_code)]

mod app;
mod draw;
pub mod kept;
pub mod levels;
pub mod preferences;
pub mod rules;
mod say;
pub mod walls;
mod world;

pub use app::launch;
