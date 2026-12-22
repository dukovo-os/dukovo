// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the service says of its own troubles, in the system's log
//! (log(1)). windowd(1) starts it with nobody at its standard error, where
//! the words go too, for one who runs it by hand.

/// syslog(3)'s priority of a daemon's warning: the facility, 3, times 8,
/// and the level, 4.
const WARNING: u8 = 3 * 8 + 4;

/// Says `why` something did not go as it should, as one line.
pub fn report(why: &str) {
    // Some of it can be another program's words.
    let line = why.replace(char::is_control, " ");
    eprintln!("actionsd: {line}");
    // With no log there is nobody else to tell.
    let _ = sysapi::kernel::log(WARNING, &line);
}

/// Has a fault of the service's own said there too.
pub fn report_faults() {
    std::panic::set_hook(Box::new(|fault| report(&fault.to_string())));
}
