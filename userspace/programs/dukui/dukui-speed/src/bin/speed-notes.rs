// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-notes [--busy | --hung]`: the Notes app over a million notes in
//! memory. With `--busy` it keeps every core busy beside them, and with
//! `--hung` its blocking tasks wait in reads that never return.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

use dukui_notes::samples::many_notes;
use dukui_notes::{NoteStore, notes_app_with};
use dukui_speed::hung::Hung;
use dukui_speed::load::Load;

/// The library's size, the largest the design holds to its budgets.
const NOTES: u64 = 1_000_000;

fn main() -> dukui::Result {
    let app = notes_app_with(|| NoteStore::in_memory(many_notes(NOTES)));
    match std::env::args().nth(1).as_deref() {
        Some("--busy") => app.model(Load).launch(),
        Some("--hung") => app.model(Hung).launch(),
        _ => app.launch(),
    }
}
