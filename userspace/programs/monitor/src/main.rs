// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! System monitor: what slows this computer, what its parts do, and the
//! programs that use most (monitor(1)).
//!
//! [`read`] reads the kernel's counters, [`second`] makes what the computer
//! did of two readings, [`programs`] says which program each process is of,
//! and [`why`] makes the sentence at the top. [`watch`] runs all of it on a
//! worker, and [`window`] shows it. When a number is wrong, begin with
//! [`read`], which names the file of each.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

mod programs;
mod read;
mod second;
#[cfg(test)]
mod tests;
mod watch;
mod why;
mod window;

use std::process::ExitCode;

use dukui::prelude::*;
use read::Sources;

/// The window over what `from` has.
fn app(from: Sources) -> App {
    App::new("org.dukovo.monitor").window(move || {
        Window::new(window::Monitor::new(from.clone())).size(816.0, 620.0).min_size(480.0, 360.0)
    })
}

fn main() -> ExitCode {
    match app(Sources::system()).launch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("monitor: {why}");
            ExitCode::FAILURE
        }
    }
}
