// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's own lines in the app's log: one line to standard error, named
//! with the app's ID, until the app's log of section 24.2 takes them over.

#[cfg(test)]
use std::cell::RefCell;
use std::fmt;
use std::sync::OnceLock;

static APP: OnceLock<String> = OnceLock::new();

/// The priority of the lines [`system`] writes to the system's log
/// (logd(8)): the user facility's warning, `<12>`.
const WARNING: u8 = 12;

thread_local! {
    /// The lines this thread wrote, which a unit test reads.
    #[cfg(test)]
    static WRITTEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Names the app in every line from now on.
pub(crate) fn name_app(id: &str) {
    // An app is named once; a second runtime in one process (a test's)
    // keeps the first name.
    let _ = APP.set(id.to_owned());
}

/// Writes a line that only a debug build's log holds: what a developer
/// should look at, never what a person must see.
pub(crate) fn debug(line: fmt::Arguments<'_>) {
    if cfg!(debug_assertions) {
        write(line);
    }
}

/// Writes a line every build's log holds: a failure nobody waits on, an
/// answer on the marks' card.
pub(crate) fn info(line: fmt::Arguments<'_>) {
    write(line);
}

/// Writes a line to the system's log too, for what must be found after the
/// app ran in a session: a program that the desktop starts has a standard
/// error nobody reads.
pub(crate) fn system(line: fmt::Arguments<'_>) {
    let text: String = format!("{}: {line}", name())
        .chars()
        .map(|letter| if letter.is_control() { ' ' } else { letter })
        .collect();
    journal(WARNING, &text);
    write(line);
}

/// Writes `line` to the system's log at `priority`, through the kernel log
/// capability, which an app's sandbox holds though its view has no
/// `/devices/kmsg`. The log is a courtesy: the app goes on whether or not
/// the line is written, and a developer's macOS or Windows has none.
pub(crate) fn journal(priority: u8, line: &str) {
    #[cfg(any(target_os = "linux", target_os = "radix"))]
    let _ = sysapi::kernel::log(priority, line);
    #[cfg(not(any(target_os = "linux", target_os = "radix")))]
    let _ = (priority, line);
}

/// A bug in the app: a debug build panics with `problem`, and a release
/// build writes it to the log and goes on as the caller says.
#[track_caller]
pub(crate) fn bug(problem: fmt::Arguments<'_>) {
    if cfg!(debug_assertions) {
        panic!("{problem}");
    }
    write(problem);
}

/// The app's ID, or DukUI's name before it is known.
fn name() -> &'static str {
    APP.get().map_or("dukui", String::as_str)
}

fn write(line: fmt::Arguments<'_>) {
    let line = line.to_string();
    eprintln!("{}: {line}", name());
    #[cfg(test)]
    WRITTEN.with_borrow_mut(|written| written.push(line));
}

/// The lines this thread wrote since the last call, for a test.
#[cfg(test)]
pub(crate) fn take() -> Vec<String> {
    WRITTEN.with_borrow_mut(std::mem::take)
}
