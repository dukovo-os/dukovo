// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! desktopd as a program (desktopd(8)), with the things of the person whose
//! session it is where the system has them. What the desktop shows and does
//! is the library's.
//!
//! It ends when its connection does. When a desktop has no taskbar, look
//! first at the system's log: `log desktop windowd desktopd` shows when the
//! window server started it, and what it said.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

use std::process::ExitCode;

use desktopd::person::Places;
use desktopd::program;

fn main() -> ExitCode {
    program::run(Places::of_the_system)
}
