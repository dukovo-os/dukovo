// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-game`: a game at its busiest, in a window, or over the whole
//! screen with `--full-screen`.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

use dukui_speed::GAME;
use dukui_speed::game::app;

fn main() -> dukui::Result {
    app(GAME, std::env::args().nth(1).is_some_and(|word| word == "--full-screen")).launch()
}
