// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-window [--masonry]`: two tabs of 1,000 rows each, or with
//! `--masonry` 200 pictures in a layout of the app's own.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

fn main() -> dukui::Result {
    let masonry = std::env::args().nth(1).is_some_and(|word| word == "--masonry");
    dukui_speed::window::app(dukui_speed::WINDOW, masonry).launch()
}
