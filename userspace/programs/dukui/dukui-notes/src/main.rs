// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui-notes`: the Notes app over the app's data folder.

#![forbid(unsafe_code)]

use dukui_notes::{NoteStore, notes_app_with};

fn main() -> dukui::Result {
    notes_app_with(|| NoteStore::in_folder(dukui::app::data_folder())).launch()
}
