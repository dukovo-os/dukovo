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
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The command that opens a terminal.
pub const PROGRAM: &str = "terminal";

/// The command that starts `words`, a program and its arguments, in the
/// desktop that listens at `socket`, with windowd's runtime folder
/// `runtime`, or none if there is no program or the socket's path is not a
/// whole one with a folder and a name.
fn command<S: AsRef<OsStr>>(
    words: &[S],
    socket: &Path,
    runtime: Option<&OsStr>,
) -> Option<Command> {
    let folder =
        socket.parent().filter(|_| socket.is_absolute() && socket.file_name().is_some())?;
    let (program, arguments) = words.split_first()?;
    let mut command = Command::new(program);
    command
        .args(arguments)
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
    start_program(&[PROGRAM], None, socket, None).map(|_| ())
}

/// Starts `words`, a program and its arguments, as a terminal is started, in
/// the desktop that listens at `socket`, and in `folder` if one is named. Its
/// window comes forward by the token `activation`, if it is given one. Returns
/// its process.
///
/// # Errors
///
/// As [`start`], and when the person may not enter `folder`.
pub fn start_program<S: AsRef<OsStr>>(
    words: &[S],
    folder: Option<&Path>,
    socket: &Path,
    activation: Option<&str>,
) -> io::Result<u32> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR");
    let Some(mut command) = command(words, socket, runtime.as_deref()) else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "the desktop's socket has no name"));
    };
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    if let Some(activation) = activation {
        command.env("XDG_ACTIVATION_TOKEN", activation);
    }
    let mut child = command.spawn()?;
    let process = child.id();
    std::thread::Builder::new().name("terminal".to_owned()).spawn(move || {
        // Its status is nobody's to read: it only must not stay a
        // zombie.
        let _ = child.wait();
    })?;
    Ok(process)
}

/// `folder` for a program to start in, or the person's home where they may
/// not enter it.
pub fn folder_or_home(folder: &Path) -> PathBuf {
    entered(folder, std::env::home_dir())
}

/// `folder`, or `home` where the person may not enter it, and the root where
/// they have none.
fn entered(folder: &Path, home: Option<PathBuf>) -> PathBuf {
    let enters = |folder: &Path| folder.is_dir() && sysapi::fs::access(folder, libc::X_OK);
    if enters(folder) {
        return folder.to_owned();
    }
    home.filter(|home| enters(home)).unwrap_or_else(|| "/".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_starts_in_its_folder_or_at_home_where_that_cannot_be_entered() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let home = here.join("src");
        let started_in = |folder: &Path, home: &Path| entered(folder, Some(home.to_owned()));
        assert_eq!(started_in(here, &home), here);
        for closed in [here.join("Cargo.toml"), here.join("nowhere")] {
            assert_eq!(started_in(&closed, &home), home);
            assert_eq!(started_in(&closed, &closed), Path::new("/"));
        }
        assert_eq!(entered(&here.join("nowhere"), None), Path::new("/"));
    }

    fn environment(command: &Command, name: &str) -> Option<Option<String>> {
        let found = command.get_envs().find(|(key, _)| *key == OsStr::new(name));
        found.map(|(_, value)| value.map(|value| value.to_string_lossy().into_owned()))
    }

    #[test]
    fn a_terminal_is_started_by_its_command_name_in_the_desktop_of_the_socket() {
        let socket = Path::new("/system/live/authd/screens/40/wayland-0");
        let command =
            command(&[PROGRAM], socket, Some(OsStr::new("/system/live/authd/run/1000"))).unwrap();
        assert_eq!(command.get_program(), PROGRAM);
        assert_eq!(command.get_args().count(), 0);
        let display = environment(&command, "WAYLAND_DISPLAY");
        assert_eq!(display, Some(Some("/system/live/authd/screens/40/wayland-0".to_owned())));
        let folder = environment(&command, "XDG_RUNTIME_DIR");
        assert_eq!(folder, Some(Some("/system/live/authd/run/1000".to_owned())));
        // A windowd with no runtime folder gives the socket's.
        let console =
            super::command(&[PROGRAM], Path::new("/tmp/runtime-1000/wayland-1"), None).unwrap();
        let folder = environment(&console, "XDG_RUNTIME_DIR");
        assert_eq!(folder, Some(Some("/tmp/runtime-1000".to_owned())));
    }

    #[test]
    fn a_socket_that_is_not_a_whole_path_starts_nothing() {
        assert!(command(&[PROGRAM], Path::new("/"), None).is_none());
        assert!(command(&[PROGRAM], Path::new(""), None).is_none());
        assert!(command(&[PROGRAM], Path::new("wayland-0"), None).is_none());
        assert!(start(Path::new("/")).is_err());
    }

    #[test]
    fn a_program_is_started_with_its_arguments_and_its_process_is_said() {
        let socket = Path::new("/tmp/runtime-1000/wayland-1");
        let words = ["/system/commands/terminal", "/system/commands/log", "-f"];
        let command = command(&words, socket, None).unwrap();
        assert_eq!(command.get_program(), words[0]);
        assert_eq!(command.get_args().collect::<Vec<_>>(), words[1..]);
        assert!(super::command::<&str>(&[], socket, None).is_none());
        assert!(start_program(&["/bin/true"], Some(Path::new("/")), socket, None).unwrap() > 0);
        assert!(start_program(&["/no/such/program"], None, socket, None).is_err());
        let nowhere = Path::new("/no/such/folder");
        assert!(start_program(&["/bin/true"], Some(nowhere), socket, None).is_err());
    }
}
