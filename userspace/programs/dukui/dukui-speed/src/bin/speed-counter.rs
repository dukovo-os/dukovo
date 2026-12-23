// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-counter [-N]`: the counter, the smallest app the speed rows open.
//! `-1` to `-10` give it an app ID of its own, so that several run at once.

#![forbid(unsafe_code)]

use dukui_speed::{COUNTER, COUNTERS, numbered};

fn main() -> dukui::Result {
    let asked = std::env::args().nth(1);
    let id = if asked.is_some() { numbered(&COUNTERS, asked.as_deref()) } else { COUNTER };
    dukui_speed::counter::app(id).launch()
}
