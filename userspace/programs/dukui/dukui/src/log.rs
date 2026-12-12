// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's own lines in the app's log: one line to standard error, named
//! with the app's ID, until the app's log of section 24.2 takes them over.

#[cfg(test)]
use std::cell::RefCell;
use std::fmt;
use std::sync::OnceLock;

static APP: OnceLock<String> = OnceLock::new();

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

/// A bug in the app: a debug build panics with `problem`, and a release
/// build writes it to the log and goes on as the caller says.
#[track_caller]
pub(crate) fn bug(problem: fmt::Arguments<'_>) {
    if cfg!(debug_assertions) {
        panic!("{problem}");
    }
    write(problem);
}

fn write(line: fmt::Arguments<'_>) {
    let line = line.to_string();
    eprintln!("{}: {line}", APP.get().map_or("dukui", String::as_str));
    #[cfg(test)]
    WRITTEN.with_borrow_mut(|written| written.push(line));
}

/// The lines this thread wrote since the last call, for a test.
#[cfg(test)]
pub(crate) fn take() -> Vec<String> {
    WRITTEN.with_borrow_mut(std::mem::take)
}
