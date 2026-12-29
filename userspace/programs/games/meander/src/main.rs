// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Meander, the snake in a garden at night. It opens its window, or plays in
//! the terminal when it is told to and where no window can open. The game is
//! in the library, so that its tests reach it.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if meander::text::is_asked_for(&arguments) || !dukui::can_show_windows() {
        return meander::text::play(arguments);
    }
    match meander::launch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("meander: {error}");
            ExitCode::FAILURE
        }
    }
}
