// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is inside a file, for programs that may reach other files too
//! (ADR 1229).
//!
//! A file may have come from anybody, and what reads a picture, a document
//! or an archive is large and meets bytes that nobody foresaw. So no
//! program that can reach a person's files reads the inside of one itself:
//! it asks a [`Workers`] here. That starts file-worker(8), a process that
//! has let go of everything but the way back, hands it the one file, and
//! ends it after its one answer. An answer comes from a process that the
//! file may have taken over, so every length, count and name in it is
//! checked before it is used ([`check`]).
//!
//! ```ignore
//! let workers = Workers::new();
//! match workers.words(&File::open(path)?, "report.odt", 1 << 20) {
//!     Ok(words) => index(words.title, &words.text),
//!     Err(Nothing::Busy) => later(path),
//!     Err(_) => {}
//! }
//! ```
//!
//! An archive that is unpacked comes out of a worker likewise, thing by
//! thing ([`unpack`]).
//!
//! This crate has none of the readers: who links it links no decoder.

#![forbid(unsafe_code)]

pub mod check;
mod reads;
pub mod unpack;
pub mod words;
mod worker;

pub use reads::{Look, Pixels, Text, Workers};
pub use worker::Worker;
