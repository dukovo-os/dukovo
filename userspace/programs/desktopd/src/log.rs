// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop says in the system's log, which `log desktopd` shows.
//!
//! The window server starts desktopd with its own standard error, which a
//! session's window server has nobody to read. So each line goes to the
//! system's log as well, and a fault of the program does too: the window
//! server starts the desktop again after one, and says only that it ended.

/// The priority of a line that nothing need be done about: the user
/// facility's notice (logd(8)).
const NOTICE: u8 = 13;

/// The priority of a fault of the program: the user facility's error.
const FAULT: u8 = 11;

/// Says `line`.
pub fn say(line: &str) {
    eprintln!("desktopd: {line}");
    keep(NOTICE, line);
}

/// Has a fault of the program kept in the system's log, as well as said
/// on the standard error as any Rust program's is.
pub fn keep_faults() {
    let says = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |fault| {
        keep(FAULT, &fault.to_string());
        says(fault);
    }));
}

fn keep(priority: u8, line: &str) {
    // The log is a courtesy: the desktop goes on without it. A record is
    // a line.
    let _ = sysapi::kernel::log(priority, &line.replace('\n', " "));
}
