// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-redraw`: a window whose every pixel changes at a press of Space.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

fn main() -> dukui::Result {
    dukui_speed::redraw::app(dukui_speed::REDRAW).launch()
}
