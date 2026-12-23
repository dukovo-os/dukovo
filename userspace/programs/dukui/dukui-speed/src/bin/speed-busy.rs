// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-busy`: a list and a dialog with busy bars.

#![forbid(unsafe_code)]

fn main() -> dukui::Result {
    dukui_speed::busy::app(dukui_speed::BUSY).launch()
}
