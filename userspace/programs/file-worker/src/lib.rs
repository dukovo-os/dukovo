// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The readers of file-worker(8): what is inside a file, by the kind that
//! its bytes and its name say it is (ADR 1229).
//!
//! Everything here runs with one file at hand and nothing else, and is
//! ended after its one answer, so it need not be safe from what it reads.
//! It is all the same: each reader checks what a file says of itself before
//! it takes memory for it, so that an honest file next to the limits is
//! shown and a hostile one costs little. Whoever asked checks the answer
//! once more (`file_inside::check`).

#![forbid(unsafe_code)]

pub mod answer;
pub mod archives;
pub mod fonts;
pub mod given;
pub mod jpeg_xl;
pub mod kinds;
pub mod office;
mod page;
mod photo;
pub mod pictures;
pub mod songs;
pub mod text;
pub mod unpack;
