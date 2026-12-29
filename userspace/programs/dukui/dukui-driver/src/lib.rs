// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui-driver`: drives DukUI apps from outside their process, for
//! the boot tests of test images (ADR 1039; the command's own
//! documentation is in its `main.rs`).
//!
//! The driver connects to windowd as any program does, binds the test
//! input that only a test image's windowd offers
//! (`dukovo_test_input_v1`), and does what its command line says: lists
//! the windows, waits for one, finds controls in their trees, presses
//! keys, types, plays an input method (composes, commits, deletes around
//! the cursor) and says what a window's text input holds, moves and clicks
//! the pointer, moves a mouse that reports as often as one for games,
//! turns the wheel, scrolls as two fingers on a touchpad do, and passes a
//! line to a `dukui-test` window. Each command says what it did in one line
//! a test can wait for.
//! When a command fails, the driver says why on its standard error and
//! ends with status 1.

#![forbid(unsafe_code)]

pub mod command;
pub mod driver;
pub mod keys;
pub mod tree;

pub use command::{Command, run};
pub use driver::{Driver, Error};
