// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Suit Yourself, four solitaire games: its rules and drawing.

#![forbid(unsafe_code)]

pub mod cards;
pub mod clock;
pub mod desktop;
pub mod freecell;
pub mod glyphs;
pub mod klondike;
pub mod layout;
pub mod look;
pub mod paint;
pub mod play;
pub mod records;
pub mod rules;
pub mod said;
pub mod session;
pub mod solver;
pub mod spider;

#[cfg(test)]
mod testing;

pub use game_kit::window::Scheme;
