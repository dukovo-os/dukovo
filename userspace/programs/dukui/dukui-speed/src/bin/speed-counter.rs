// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-counter [--japanese]`: the counter, the smallest app the speed
//! rows open. With `--japanese` one of its labels is in Japanese.

#![forbid(unsafe_code)]

fn main() -> dukui::Result {
    let japanese = std::env::args().nth(1).is_some_and(|word| word == "--japanese");
    let app = if japanese { dukui_speed::counter::japanese_app } else { dukui_speed::counter::app };
    app(dukui_speed::COUNTER).launch()
}
