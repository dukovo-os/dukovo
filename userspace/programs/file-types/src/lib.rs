// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What kind of file a file is, and what may be done with it.
//!
//! The kinds are the system's own list (types(5)). Each has a media type for
//! its name, words for a person, an icon, the endings of its files and how
//! they begin (ADR 0760). [`system`] has the list, which is built into each
//! program that asks for it: to read a thousand kinds from their files took
//! longer than all else that a small program does as it starts.
//!
//! ```
//! let kinds = file_types::system();
//! let kind = kinds.by_name("Holiday.JPG").expect("the list has pictures");
//! assert_eq!((kind.name(), kind.words()), ("image/jpeg", "JPEG picture"));
//! assert_eq!(kinds.class_of("Holiday.JPG").word(), "picture");
//! ```
//!
//! **The name decides first.** The bytes a file begins with are asked where
//! its name says nothing, and to say truly of a script what it would run.
//! Of an open file its first [`HEAD`] bytes are compared at fixed places,
//! and parsed by nothing.
//!
//! [`opening`] says what a double press on a file does. No answer of it is
//! that something starts. [`marks`] has the mark of a file that came from
//! elsewhere (ADR 1228), and [`Look`] all of this for an open file.

#![forbid(unsafe_code)]

mod first_bytes;
mod kinds;
mod look;
pub mod marks;
mod opening;

pub use kinds::form::HEAD;
pub use kinds::{Acts, Class, Kind, Kinds};
pub use look::Look;
pub use opening::{Opening, opening};

/// The type of plain text, which every text is a kind of.
pub const TEXT: &str = "text/plain";

/// The type of a script that no kind of the list runs.
pub const SCRIPT: &str = "text/x-script";

/// The type of any file: what is opened by who opens everything.
pub const ANYTHING: &str = "application/octet-stream";

/// The system's list.
#[must_use]
pub const fn system() -> &'static Kinds {
    &kinds::SYSTEM
}
