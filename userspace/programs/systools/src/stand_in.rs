// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Programs that tests write and then run.

use std::path::Path;
use std::process::Command;

/// Writes the program `script` at `path`. A shell writes it, not the test:
/// what this process has open for writing is open for a moment in whatever
/// another test starts just then, and a file that is open for writing does
/// not run (ETXTBSY).
pub(crate) fn program(path: &Path, script: &str) {
    let write = r#"printf '%s' "$1" > "$0" && chmod 755 "$0""#;
    let wrote = Command::new("/bin/sh").args(["-c", write]).arg(path).arg(script).status();
    assert!(wrote.unwrap().success(), "writing {}", path.display());
}
