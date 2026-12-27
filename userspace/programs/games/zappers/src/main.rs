// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Zenith Zappers, a small ship under a sky of drones. The game is in the
//! library, so that its tests reach it.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    match zappers::launch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("zappers: {error}");
            ExitCode::FAILURE
        }
    }
}
