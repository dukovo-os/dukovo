// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboard's aids for a person who cannot hold two keys at once or
//! press one briefly (ADRs 0325 and 0889), which the consoles and the
//! desktop share, so that a key held by sticky keys holds the same in
//! both.
//!
//! Nothing here reads a keyboard or tells a program of a key.
//! consoled(8) and windowd(1) each give these rules the keys as they
//! come, and each makes a modifier hold in its own way: consoled by
//! what it types, windowd by what it tells the programs is down.
//!
//! - [`sticky`] is sticky keys: Shift, Ctrl, Alt and, in the desktop,
//!   Super pressed and let go alone hold for the next key, pressed
//!   twice hold until pressed again, and Shift pressed five times turns
//!   sticky keys on or off.
//! - [`slow`] is slow keys: a key counts only once it has been held a
//!   while.
//! - [`settings`] is accessibility.toml(5), the consoles' file that
//!   turns them on, which the desktop follows for what a person has
//!   not set there.

#![forbid(unsafe_code)]

pub mod settings;
pub mod slow;
pub mod sticky;

pub use slow::SlowKeys;
pub use sticky::{Did, Modifier, Sticky};
