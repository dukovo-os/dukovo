// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Notes app of appendix A.1, with its preferences of A.2: the sample
//! app the handbook reads from, and the one measured with a million notes.
//!
//! `store.rs` keeps one file per note, `library.rs` holds the model every
//! window shares and its commands, `order.rs` where a note sorts,
//! `listing.rs` the notes one window lists, `window.rs` the window and the
//! app, `prefs.rs` the preferences and `samples.rs` notes by the million.
//! `main.rs` launches the app over its data folder. `tests.rs`,
//! `window_tests.rs` and `budget.rs` test them.

#![forbid(unsafe_code)]

#[cfg(test)]
mod budget;
mod library;
mod listing;
mod order;
mod prefs;
pub mod samples;
mod store;
#[cfg(test)]
mod tests;
mod window;
#[cfg(test)]
mod window_tests;

pub use store::{Note, NoteId, NoteStore};
pub use window::notes_app_with;
