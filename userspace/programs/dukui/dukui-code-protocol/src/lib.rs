// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app that edits code, coded(8) and code-parser(8) tell each other
//! (ADR 1358).
//!
//! An app asks coded for a parser ([`service`]) and gets one end of a
//! socket, at whose other end a process waits that holds nothing else. From
//! there on the two talk alone: the app sends a text once, in a memory file,
//! and then each edit ([`ToParser`]); the parser answers with what is to be
//! colored in the part that shows, and with folds and brackets when it is
//! asked ([`FromParser`]), or with what is asked of the whole text
//! ([`Question`]), as its lists and names.
//!
//! Neither side believes the other. The text may come from anybody, and it
//! is read by a library in C, so what a parser says is held against the text
//! by whoever hears it. An app may be anybody's too, so the parser bounds
//! each number that it is given. What does not read as a message at all is
//! [`Malformed`], and ends the connection.
//!
//! An app may have been built for an older system than the one it runs on, so
//! the number of a message and its fields stay what they are, and more to say
//! gets a number of its own. The other way around nothing holds: a parser ends
//! the connection at a number that it does not know. The system comes with its
//! parser, and an app needs the system that it was built for or a later one.
//!
//! Offsets are bytes of the text in UTF-8, and lie on characters' bounds.

#![forbid(unsafe_code)]

mod fields;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod frame;
mod language;
mod messages;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod service;
mod token;
mod whole;

pub use fields::Malformed;
pub use language::Language;
pub use messages::{Around, FromParser, NoColors, Replace, ToParser};
pub use token::{Span, Token};
pub use whole::{
    Answer, Defined, ITEMS_MAX, Item, List, NAMES_MAX, Names, Question, Structure, WITHIN_MAX,
};

/// The largest text that a parser takes, in bytes. An offset fits in 32
/// bits, and a text of this size with its tree fits in what a parser may
/// hold only if it is simple.
pub const TEXT_MAX: usize = 200 << 20;

/// How large all the texts of one parser may be together.
pub const TEXTS_MAX: usize = 256 << 20;

/// How many texts one parser keeps at a time: more than an app has tabs
/// that show.
pub const DOCUMENTS_MAX: usize = 256;

/// The longest part of a text that is colored at once: many times what the
/// largest screen shows.
pub const SHOWN_MAX: usize = 1 << 20;

/// How many spans one answer has at the most. A part with more is answered
/// up to where they end.
pub const SPANS_MAX: usize = 1 << 16;

/// How many folds of a text are told. The rest cannot be folded.
pub const FOLDS_MAX: usize = 1 << 16;
