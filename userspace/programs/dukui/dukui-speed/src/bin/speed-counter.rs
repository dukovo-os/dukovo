// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-counter`: the counter, the smallest app the speed rows open.

#![forbid(unsafe_code)]

fn main() -> dukui::Result {
    dukui_speed::counter::app(dukui_speed::COUNTER).launch()
}
