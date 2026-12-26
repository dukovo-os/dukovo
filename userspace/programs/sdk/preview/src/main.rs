// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program that `dukovo preview` starts, which is no command of its own:
//! it is told what to show on its standard input ([`Opening`]), and closes
//! when that ends, as it does when `dukovo` is ended.
#![forbid(unsafe_code)]

use std::io::{self, BufReader, Read};
use std::process::ExitCode;

use app_watch::Opening;
use dukovo_preview::window;

fn main() -> ExitCode {
    // `dukovo` asks so whether this is the window of its own release.
    if std::env::args_os().nth(1).is_some_and(|word| word == "--version") {
        println!("{} {}", env!("CARGO_BIN_NAME"), env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let mut input = BufReader::new(io::stdin());
    let opening = match Opening::read(&mut input) {
        Ok(opening) => opening,
        Err(why) => {
            eprintln!("error: {why}");
            eprintln!("hint: `dukovo preview` starts this program.");
            return ExitCode::FAILURE;
        }
    };
    // Nothing else comes on it but its end.
    let ends = move || _ = input.read_to_end(&mut Vec::new());
    match window::show(opening, ends) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("error: {why}");
            ExitCode::FAILURE
        }
    }
}
