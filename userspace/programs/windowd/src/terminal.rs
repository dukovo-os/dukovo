// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Ctrl+Alt+T: a terminal in the desktop.
//!
//! The chord starts `terminal`, found on the person's PATH, with
//! WAYLAND_DISPLAY and XDG_RUNTIME_DIR naming this desktop's socket, so
//! that its window shows here and not in another desktop of the person's.
//! It runs in a process group of its own, so that a signal sent to
//! windowd's group does not reach it, and has the null device for its
//! standard input, output and error: windowd's own go where windowd's
//! log does. A thread waits for it, so that it never stays a zombie.
//! The key reaches no program (`keys`).

use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// The command that opens a terminal.
pub const PROGRAM: &str = "terminal";

/// The command that starts a terminal in the desktop that listens at
/// `socket`, or none if the socket's path has no folder or no name.
pub fn command(socket: &Path) -> Option<Command> {
    let (folder, name) = (socket.parent()?, socket.file_name()?);
    let mut command = Command::new(PROGRAM);
    command
        .env("WAYLAND_DISPLAY", name)
        .env("XDG_RUNTIME_DIR", folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    Some(command)
}

/// Starts a terminal in the desktop that listens at `socket`.
///
/// # Errors
///
/// Why `terminal` could not be started: not on the PATH, or the system
/// has no room for another process or thread.
pub fn start(socket: &Path) -> io::Result<()> {
    let Some(mut command) = command(socket) else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "the desktop's socket has no name"));
    };
    let mut child = command.spawn()?;
    std::thread::Builder::new().name("terminal".to_owned()).spawn(move || {
        // Its status is nobody's to read: it only must not stay a
        // zombie.
        let _ = child.wait();
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    fn environment(command: &Command, name: &str) -> Option<Option<String>> {
        let found = command.get_envs().find(|(key, _)| *key == OsStr::new(name));
        found.map(|(_, value)| value.map(|value| value.to_string_lossy().into_owned()))
    }

    #[test]
    fn a_terminal_is_started_by_its_command_name_in_the_desktop_of_the_socket() {
        let command = command(Path::new("/tmp/runtime-1000/wayland-1")).unwrap();
        assert_eq!(command.get_program(), PROGRAM);
        assert_eq!(command.get_args().count(), 0);
        let socket = environment(&command, "WAYLAND_DISPLAY");
        assert_eq!(socket, Some(Some("wayland-1".to_owned())));
        let folder = environment(&command, "XDG_RUNTIME_DIR");
        assert_eq!(folder, Some(Some("/tmp/runtime-1000".to_owned())));
    }

    #[test]
    fn a_socket_with_no_folder_or_no_name_starts_nothing() {
        assert!(command(Path::new("/")).is_none());
        assert!(command(Path::new("")).is_none());
        assert!(start(Path::new("/")).is_err());
    }
}
