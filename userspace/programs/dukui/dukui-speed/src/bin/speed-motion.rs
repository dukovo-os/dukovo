// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-motion`: a window and a dialog in which a mark always moves, or a
//! list's row with `--row`.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

use dukui_speed::MOTION;
use dukui_speed::motion::{Place, app};

fn main() -> dukui::Result {
    let row = std::env::args().nth(1).is_some_and(|word| word == "--row");
    app(MOTION, if row { Place::Row } else { Place::Window }).launch()
}
