// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The other programs a window starts: the terminal, for text and for
//! programs without a window of their own, an app by its bundle, and the
//! settings.
//!
//! Each runs on by itself. What it says goes nowhere, and only one that
//! could not be started at all is said here.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};

use dukui::{Text, t};

/// Opens a terminal in `folder` that runs `program` with `arguments`, or a
/// shell without one.
pub fn terminal(folder: &str, program: &[&str]) -> Result<(), Text> {
    let mut terminal = Command::new("terminal");
    terminal.current_dir(folder).args(program);
    start(terminal, |why| t!("atlas-no-terminal", why = why))
}

/// Lets the program at `path` be run by whoever may read it.
pub fn allow(path: &str) -> Result<(), Text> {
    let give = || {
        let mut rights = fs::metadata(path)?.permissions();
        let mode = rights.mode();
        // Each who may read it may run it too.
        let run = mode | (mode & 0o444) >> 2;
        if run != mode {
            rights.set_mode(run);
            fs::set_permissions(path, rights)?;
        }
        std::io::Result::Ok(())
    };
    give().map_err(|why| t!("atlas-not-allowed-to-run", why = why.to_string()))
}

/// Opens the page `name` of the manual.
pub fn manual(name: &str) -> Result<(), Text> {
    terminal("/", &["man", name])
}

/// Starts the app whose bundle has the name `id`.
pub fn app(id: &str) -> Result<(), Text> {
    let mut bundle = Command::new("/system/commands/bundle");
    bundle.args(["run", id]);
    start(bundle, |why| t!("atlas-no-app", why = why))
}

/// Opens the page `page` of the settings.
pub fn settings(page: &str) -> Result<(), Text> {
    let mut settings = Command::new("settings");
    settings.arg(page);
    start(settings, |why| t!("atlas-no-settings", why = why))
}

/// Whether the program with the number `process` has a window here that can
/// be brought to the front.
#[must_use]
pub fn has_window(_process: u32) -> bool {
    false
}

/// Brings the window of the program with the number `process` to the front.
pub fn bring_forward(_process: u32) {}

fn start(mut program: Command, or: impl FnOnce(String) -> Text) -> Result<(), Text> {
    program.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = program.spawn().map_err(|why| or(why.to_string()))?;
    // Somebody has to wait for it, or it stays in the list of processes
    // once it ended.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::allow;
    use crate::scratch::Scratch;

    #[test]
    fn who_may_read_a_program_may_run_it_then() {
        let scratch = Scratch::new();
        scratch.write("a.sh", "echo a");
        let path = scratch.path("a.sh");
        let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        allow(&path).unwrap();
        assert_eq!(mode(), 0o750);
        allow(&path).unwrap();
        assert_eq!(mode(), 0o750);
        assert!(allow(&scratch.path("gone")).is_err());
    }
}
