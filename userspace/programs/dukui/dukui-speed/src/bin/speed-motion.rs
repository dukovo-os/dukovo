// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-motion`: a list and a dialog in which a mark always moves.

#![forbid(unsafe_code)]

fn main() -> dukui::Result {
    dukui_speed::motion::app(dukui_speed::MOTION).launch()
}
