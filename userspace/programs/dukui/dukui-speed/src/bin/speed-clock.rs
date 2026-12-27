// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-clock [-N]`: a clock with seconds. `-1` and `-2` give it an app ID
//! of its own, so that two run at once.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

use dukui_speed::{CLOCKS, numbered};

fn main() -> dukui::Result {
    dukui_speed::clock::app(numbered(&CLOCKS, std::env::args().nth(1).as_deref())).launch()
}
