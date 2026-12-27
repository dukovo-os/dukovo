// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rubble Rebound's rules and drawing.

#![forbid(unsafe_code)]

pub mod desktop;
pub mod game;
pub mod levels;
pub mod look;
pub mod paint;
pub mod physics;
pub mod play;
pub mod records;
pub mod said;

pub use game_kit::window::Scheme;
