// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Ctrl+Alt+T: a terminal in a desktop that `desktop` started. A screen
//! session's window server asks sessiond instead, and authd starts the
//! terminal as the person (`session`).
//!
//! The chord starts `terminal`, found on the person's PATH, with
//! WAYLAND_DISPLAY the whole path of this desktop's socket, so that its
//! window shows here and not in another desktop of the person's. Its
//! XDG_RUNTIME_DIR is windowd's own, the person's runtime folder; only a
//! windowd started with none gives the socket's folder.
//! It runs in a process group of its own, so that a signal sent to
//! windowd's group does not reach it, and has the null device for its
//! standard input, output and error: windowd's own go where windowd's
//! log does. A thread waits for it, so that it never stays a zombie.
//! The key reaches no program (`keys`).

use std::ffi::OsStr;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// The command that opens a terminal.
pub const PROGRAM: &str = "terminal";

/// The command that starts a terminal in the desktop that listens at
/// `socket`, with windowd's runtime folder `runtime`, or none if the
/// socket's path is not a whole one with a folder and a name.
pub fn command(socket: &Path, runtime: Option<&OsStr>) -> Option<Command> {
    let folder =
        socket.parent().filter(|_| socket.is_absolute() && socket.file_name().is_some())?;
    let mut command = Command::new(PROGRAM);
    command
        .env("WAYLAND_DISPLAY", socket)
        .env(
            "XDG_RUNTIME_DIR",
            runtime.filter(|runtime| !runtime.is_empty()).unwrap_or(folder.as_os_str()),
        )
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
    let runtime = std::env::var_os("XDG_RUNTIME_DIR");
    let Some(mut command) = command(socket, runtime.as_deref()) else {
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
    use super::*;

    fn environment(command: &Command, name: &str) -> Option<Option<String>> {
        let found = command.get_envs().find(|(key, _)| *key == OsStr::new(name));
        found.map(|(_, value)| value.map(|value| value.to_string_lossy().into_owned()))
    }

    #[test]
    fn a_terminal_is_started_by_its_command_name_in_the_desktop_of_the_socket() {
        let socket = Path::new("/system/live/authd/screens/40/wayland-0");
        let command = command(socket, Some(OsStr::new("/system/live/authd/run/1000"))).unwrap();
        assert_eq!(command.get_program(), PROGRAM);
        assert_eq!(command.get_args().count(), 0);
        let display = environment(&command, "WAYLAND_DISPLAY");
        assert_eq!(display, Some(Some("/system/live/authd/screens/40/wayland-0".to_owned())));
        let folder = environment(&command, "XDG_RUNTIME_DIR");
        assert_eq!(folder, Some(Some("/system/live/authd/run/1000".to_owned())));
        // A windowd with no runtime folder gives the socket's.
        let console = super::command(Path::new("/tmp/runtime-1000/wayland-1"), None).unwrap();
        let folder = environment(&console, "XDG_RUNTIME_DIR");
        assert_eq!(folder, Some(Some("/tmp/runtime-1000".to_owned())));
    }

    #[test]
    fn a_socket_that_is_not_a_whole_path_starts_nothing() {
        assert!(command(Path::new("/"), None).is_none());
        assert!(command(Path::new(""), None).is_none());
        assert!(command(Path::new("wayland-0"), None).is_none());
        assert!(start(Path::new("/")).is_err());
    }
}
