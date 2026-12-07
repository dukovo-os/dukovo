// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop says that is kept in the system's log as well
//! (log(1), ADR 0891): why a window server ended, and why a desktop did.
//!
//! A person reads the desktop's lines on the standard error of the
//! `desktop` they started. One started at their sign-in says them on a
//! console that is cleared when they sign out, and a desktop that did
//! not come up is asked after later: so the lines that say why are in
//! the log too, where `log desktop windowd` shows them to the person
//! whose desktop it was.

use std::fs::OpenOptions;
use std::io::Write;

/// The system's log, which takes a line from any program and says
/// whose it is.
const LOG: &str = "/devices/kmsg";

/// Keeps `line` in the system's log. A log that cannot be written to,
/// as on a system that has none, keeps nothing: the line was said.
pub fn keep(line: &str) {
    // A record is a line.
    let line = line.replace('\n', " ");
    if let Ok(mut log) = OpenOptions::new().write(true).open(LOG) {
        let _ = log.write_all(line.as_bytes());
    }
}

/// Says `line` on the standard error as the desktop's, and keeps it in
/// the system's log.
pub fn say(line: &str) {
    eprintln!("desktop: {line}");
    keep(line);
}

/// Has a fault of this program's own kept in the system's log, as well
/// as said on the standard error as any Rust program's is.
pub fn keep_faults() {
    let says = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |fault| {
        keep(&fault.to_string());
        says(fault);
    }));
}
