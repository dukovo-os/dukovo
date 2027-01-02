// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `sign-in-window dukovo://sign-in/N`: opens the window of the sign-in that
//! docd(8) knows by the number N (sign-in-window(1)).

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args_os().len() != 2 {
        eprintln!("sign-in-window: the desktop opens it, for an app that asks to sign in");
        return ExitCode::from(2);
    }
    match sign_in_window::launch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("sign-in-window: {why}");
            ExitCode::FAILURE
        }
    }
}
