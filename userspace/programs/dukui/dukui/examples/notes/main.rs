// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Notes app of appendix A.1, with its preferences of A.2.
//!
//! `store.rs` keeps one file per note, `library.rs` holds the model every
//! window shares and its commands, `order.rs` where a note sorts,
//! `listing.rs` the notes one window lists, `window.rs` the window and the
//! app, and `prefs.rs` the preferences. With the `testing` feature,
//! `tests.rs`, `window_tests.rs` and `budget.rs` test them.

#![forbid(unsafe_code)]

#[cfg(all(test, feature = "testing"))]
mod budget;
mod library;
mod listing;
mod order;
mod prefs;
mod store;
#[cfg(all(test, feature = "testing"))]
mod tests;
mod window;
#[cfg(all(test, feature = "testing"))]
mod window_tests;

fn main() -> dukui::Result {
    window::notes_app_with(|| store::NoteStore::in_folder(dukui::app::data_folder())).launch()
}
