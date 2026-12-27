// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `text-editor [--wait] [--line N] [FILE...]`: opens each file
//! (text-editor(1)). DukUI reads the files and the line.

#![forbid(unsafe_code)]

fn main() -> dukui::Result {
    let waits = std::env::args_os().take_while(|word| word != "--").any(|word| word == "--wait");
    text_editor::launch(waits)
}
