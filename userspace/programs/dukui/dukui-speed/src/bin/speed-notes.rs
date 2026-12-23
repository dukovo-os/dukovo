// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-notes [--busy]`: the Notes app over a million notes in memory. With
//! `--busy` it keeps every core busy beside them.

#![forbid(unsafe_code)]

use dukui_notes::samples::many_notes;
use dukui_notes::{NoteStore, notes_app_with};
use dukui_speed::load::Load;

/// The library's size, the largest the design holds to its budgets.
const NOTES: u64 = 1_000_000;

fn main() -> dukui::Result {
    let app = notes_app_with(|| NoteStore::in_memory(many_notes(NOTES)));
    let busy = std::env::args().nth(1).is_some_and(|word| word == "--busy");
    if busy { app.model(Load).launch() } else { app.launch() }
}
