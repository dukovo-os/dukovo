// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Mine Mosaic, a mine-finding puzzle: its rules and drawing.

#![forbid(unsafe_code)]

pub mod board;
pub mod desktop;
pub mod look;
pub mod make;
pub mod paint;
pub mod play;
pub mod records;
pub mod said;
pub mod solver;

pub use game_kit::window::Scheme;
