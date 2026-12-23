// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `atlas [PLACE...]`: opens each place in Atlas (atlas(1)).

#![forbid(unsafe_code)]

fn main() -> dukui::Result {
    atlas::launch()
}
