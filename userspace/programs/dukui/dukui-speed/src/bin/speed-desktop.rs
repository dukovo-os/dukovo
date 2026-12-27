// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-desktop CONNECTION [plain]`: the system's desktop, desktopd(8),
//! with the apps and the home folder of the rows. The window server that
//! dukui-speed brings starts it in place of the installed one.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

use std::path::Path;
use std::process::ExitCode;

use dukui_speed::places;

fn main() -> ExitCode {
    let Some(home) = std::env::var_os("HOME") else {
        eprintln!("speed-desktop: there is no HOME, where the rows keep its things");
        return ExitCode::from(2);
    };
    desktopd::program::run(|_| places::of_the_rows(Path::new(&home)))
}
