// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-game`: a game at its busiest, in a window, or over the whole
//! screen with `--full-screen`. With `--in-rounds` it draws ten frames at
//! each press of Space instead of frame after frame.

#![forbid(unsafe_code)]

use dukui_speed::GAME;
use dukui_speed::game::app;

fn main() -> dukui::Result {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let has = |word: &str| words.iter().any(|one| one == word);
    app(GAME, has("--full-screen"), has("--in-rounds")).launch()
}
