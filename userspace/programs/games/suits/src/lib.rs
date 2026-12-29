// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Suit Yourself: five solitaires and one deck. The rules are in [`rules`]
//! and what finds a way to win in [`solver`]; what stays on the disk is in
//! [`kept`], and the words for cards and moves in `say`. [`launch`] opens
//! the window, in which `draw` paints the deck and the cloth.

#![forbid(unsafe_code)]

mod app;
mod draw;
pub mod kept;
pub mod preferences;
pub mod rules;
mod say;
pub mod solver;

pub use app::launch;
