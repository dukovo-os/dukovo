// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rubble Rebound opens its window. The game is in the library, so that its
//! tests reach it.

#![forbid(unsafe_code)]

fn main() -> dukui::Result {
    rubble::launch()
}
