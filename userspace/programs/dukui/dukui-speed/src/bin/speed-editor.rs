// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-editor [FILE]`: a `text_editor` over a file.

#![forbid(unsafe_code)]

fn main() -> dukui::Result {
    dukui_speed::editor::app(dukui_speed::EDITOR).launch()
}
