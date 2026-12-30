// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Suit Yourself, five solitaires with one deck. The game is in the
//! library, so that its tests reach it.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    match suits::launch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("suits: {error}");
            ExitCode::FAILURE
        }
    }
}
