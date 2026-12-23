// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-counter [-N | --japanese]`: the counter, the smallest app the speed
//! rows open. `-1` to `-10` give it an app ID of its own, so that several run
//! at once. With `--japanese` one of its labels is in Japanese.

#![forbid(unsafe_code)]

use dukui_speed::{COUNTER, COUNTERS, counter, numbered};

fn main() -> dukui::Result {
    let asked = std::env::args().nth(1);
    match asked.as_deref() {
        Some("--japanese") => counter::japanese_app(COUNTER).launch(),
        Some(number) => counter::app(numbered(&COUNTERS, Some(number))).launch(),
        None => counter::app(COUNTER).launch(),
    }
}
