// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screen reader's rules (ADRs 0324 and 0884), which the consoles
//! and the desktop share, so that a shell reads the same in both.
//!
//! Neither speaks here. consoled(8) decides what is said of a console
//! and desktop-reader(8) what is said of a window; each gives this
//! library the page it reads, as a [`Page`], and its way to readerd(8),
//! as a [`Voice`].
//!
//! - [`key`] is the reader key, Caps Lock or Insert: held, it makes the
//!   keys pressed with it the reader's, and pressed twice it is itself.
//! - [`rules`] is what is said: text as a program writes it, a line at
//!   a time; what a key moved the cursor onto when the program wrote
//!   nothing; and the lines, words and characters around the review
//!   cursor, which the reader's keys move.
//! - [`tree`] is what a window holds as its program says it, in the
//!   updates it pushes (dukovo-accessibility(7)), and [`says`] what is
//!   said of one thing in it.
//!
//! When the reader says too much, too little or the wrong thing, start
//! with the kernel flag `reader-log`, which has readerd log each thing
//! it is given to say, and with the boot tests `screen-reader` and
//! `desktop-reader`, which read that log.

#![forbid(unsafe_code)]

pub mod key;
pub mod rules;
pub mod says;
pub mod tree;

pub use key::{Pressed, ReaderKey};
pub use rules::{Page, Reading, SETTLE, Typed, Voice, sayable};
