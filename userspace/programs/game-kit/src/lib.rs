// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Dukovo's desktop games share (ADR 0950, ADR 0951): seeded random
//! numbers, sines of whole degrees, best scores kept in the game's own
//! folder, keys named by their place on the keyboard, and the window on
//! the desktop.
//!
//! Each game keeps its rules and its drawing; this crate holds the parts
//! that must behave the same in all of them. [`random`] and [`angles`]
//! make a seed replay the same game on every machine, [`scores`] merges
//! and saves records so two copies of a game lose nothing, and [`keys`]
//! names the evdev key codes the window server sends. [`window`] opens the game's window on the
//! desktop and tells the game what happens to it. When a record goes
//! missing, look for the `.bad` file beside it in the game's own folder,
//! `/users/.app-data/<the person's number>/<the game's name>`, which only
//! the game and an administrator reach (ADR 1099).

#![forbid(unsafe_code)]

pub mod angles;
pub mod keys;
pub mod random;
pub mod scores;
pub mod window;
