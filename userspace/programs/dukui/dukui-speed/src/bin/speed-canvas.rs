// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-canvas`: a text field beside a still drawing of 2,000 shapes.

#![forbid(unsafe_code)]

fn main() -> dukui::Result {
    dukui_speed::canvas::app(dukui_speed::CANVAS).launch()
}
