// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-atlas [--files=SOCKET] [--finds=SOCKET] [PLACE...]`: Atlas as it
//! ships, with the docd(8) and the findd(8) that listen at these.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

use atlas::common::Common;
use file_kit::places::Places;
use file_kit::search::Finder;
use file_kit::work::Docd;

/// The socket that `option` names on the command line.
fn socket(option: &str) -> Option<String> {
    std::env::args().find_map(|word| word.strip_prefix(option).map(str::to_owned))
}

fn main() -> dukui::Result {
    let (files, finds) = (socket("--files="), socket("--finds="));
    let common = move || {
        let mut common = Common::new(Places::new(atlas::home()), sysapi::process::uid());
        if let Some(files) = &files {
            common = common.served_by(Docd::new(files));
        }
        if let Some(finds) = &finds {
            common = common.finding_with(Finder::at(finds, atlas::home()));
        }
        common
    };
    atlas::app(common).launch()
}
