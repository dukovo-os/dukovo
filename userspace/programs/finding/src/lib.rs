// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Finding files by their names and by the words in them, as Atlas, the
//! desktop and search(1) do it with findd(8), which keeps the index
//! (ADR 1230).
//!
//! - [`question`]: what a person types, `tax kind:document changed:week`,
//!   as a model; [`when`] and [`sizes`] are its days and sizes.
//! - [`letters`]: text as a search sees it, and cut into words.
//! - [`names`]: which of many names hold the words, and where. The names
//!   of the index and those of a folder that is not in it go through the
//!   same few lines. [`hits`]: where in one name they are, to mark them.
//! - [`order`]: which file stands before which.
//! - [`walk`]: looking through folders that are in no index, and [`text`]
//!   what is read inside the files there.
//! - [`lines`]: the line of a file in which the words are.
//! - [`ask`]: what programs ask findd, and what it answers; [`client`]
//!   asks it.
//! - [`folders`]: which folders can be in the index.
//!
//! A file that is not found though its name has the word is missed in
//! [`names`] or left out by [`question`]; one that stands at the wrong
//! place is ordered in [`order`].

#![forbid(unsafe_code)]

pub mod ask;
pub mod class;
pub mod client;
pub mod folders;
pub mod hits;
pub mod letters;
pub mod lines;
pub mod names;
pub mod order;
pub mod question;
pub mod sizes;
#[cfg(feature = "testing")]
pub mod testing;
pub mod text;
pub mod walk;
pub mod when;
