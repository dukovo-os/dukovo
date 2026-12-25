// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-atlas --files=SOCKET [PLACE...]`: Atlas as it ships, with the
//! docd(8) that listens at `SOCKET`.

#![forbid(unsafe_code)]

use atlas::common::Common;
use file_kit::places::Places;
use file_kit::work::Docd;

fn main() -> dukui::Result {
    let common = || Common::new(Places::new(atlas::home()), sysapi::process::uid());
    let socket = std::env::args().find_map(|word| word.strip_prefix("--files=").map(str::to_owned));
    match socket {
        Some(socket) => atlas::app(move || common().served_by(Docd::new(socket))).launch(),
        None => atlas::app(common).launch(),
    }
}
