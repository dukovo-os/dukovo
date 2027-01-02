// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Programs that tests write and then run, and what tests share with the
//! programs that others start meanwhile.

use std::io;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

/// Writes the program `script` at `path`. A shell writes it, not the test:
/// what this process has open for writing is open for a moment in whatever
/// another test starts just then, and a file that is open for writing does
/// not run (ETXTBSY).
pub(crate) fn program(path: &Path, script: &str) {
    let write = r#"printf '%s' "$1" > "$0" && chmod 755 "$0""#;
    let wrote = Command::new("/bin/sh").args(["-c", write]).arg(path).arg(script).status();
    assert!(wrote.unwrap().success(), "writing {}", path.display());
}

/// Whether `bind` gets a port that was given up, within some seconds. What
/// another test starts just then has the socket open too for a moment.
pub(crate) fn gets_its_port<T>(bind: impl Fn() -> io::Result<T>) -> bool {
    (0..1000).any(|_| {
        let bound = bind().is_ok();
        if !bound {
            thread::sleep(Duration::from_millis(10));
        }
        bound
    })
}
