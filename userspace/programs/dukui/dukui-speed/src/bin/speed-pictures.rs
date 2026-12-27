// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-pictures --in=FOLDER`: a list of the photos in a folder.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let folder =
        std::env::args().skip(1).find_map(|word| word.strip_prefix("--in=").map(String::from));
    let Some(folder) = folder else {
        eprintln!("usage: speed-pictures --in=FOLDER");
        return ExitCode::FAILURE;
    };
    let launched = dukui_speed::pictures::app(dukui_speed::PICTURES, Path::new(&folder))
        .map_err(|why| format!("{folder}: {why}"))
        .and_then(|app| app.launch().map_err(|why| why.to_string()));
    match launched {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("speed-pictures: {why}");
            ExitCode::FAILURE
        }
    }
}
