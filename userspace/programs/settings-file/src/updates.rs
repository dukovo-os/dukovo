// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether a system update waits, as updated(8)'s list says: the one rule
//! that the desktop's power menu and Settings' Home go by.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

/// The most of updated's list that is read: far more than the apps of a
/// machine fill.
const MOST: u64 = 64 * 1024;

/// Whether the list `told` of updated(8), one item a line, has a system
/// update that waits for the person. An app's item begins with an ID, which
/// has a dot, and a system's with a name, which has none. A line that begins
/// with "tonight " means that the computer restarts for it by itself. A list
/// that cannot be read has none.
#[must_use]
pub fn waits(told: &Path) -> bool {
    let mut text = String::new();
    let read = File::open(told).and_then(|file| file.take(MOST).read_to_string(&mut text));
    let system = |line: &str| {
        let first = line.split(' ').next();
        first.is_some_and(|first| !first.is_empty() && !first.contains('.'))
    };
    read.is_ok()
        && !text.lines().any(|line| line.starts_with("tonight "))
        && text.lines().any(system)
}
