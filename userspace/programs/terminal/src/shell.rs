// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Starting what runs in a tab: the person's shell, or the command the
//! terminal was started with, on a pseudo-terminal of its own.
//!
//! The program gets the terminal as its controlling terminal, in a
//! session of its own, as login_tty(3) sets one up; so Ctrl+C reaches
//! what runs in the tab and nothing else, and closing the tab hangs
//! the session up (SIGHUP).
//!
//! The shell is the one the account signs in to. It is not started as
//! a login shell: the person has signed in, and the session's settings
//! are in the environment the terminal was started with.
//!
//! Starting is a fork, which a process may do while it has one thread
//! (`sysapi::process::fork`). The terminal has one.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use sysapi::process::{self, Fork};
use sysapi::terminal::{self, Pty, WindowSize};
use sysapi::{Pid, fd};

/// What programs in a tab are told the terminal is. xterm's sequences
/// are what the terminal reads and its keys send, with 256 colours.
const TERM: &str = "xterm-256color";

/// The shell of an account that names none, and of one the user
/// database does not know.
const SHELL: &str = "/system/commands/nukesh";

/// What a tab runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    /// The command and its arguments, in place of the shell.
    pub command: Option<Vec<OsString>>,
    /// The folder it starts in: the terminal's own when none is named
    /// or it is gone.
    pub folder: Option<PathBuf>,
    /// Whether the tab stays once the command ended, and closes at a key.
    pub stays: bool,
}

/// What was started in a tab.
#[derive(Debug)]
pub struct Started {
    /// The pseudo-terminal's number ([`number_of`]).
    pub terminal: u64,
    /// The terminal emulator's side of the pseudo-terminal, which does
    /// not block.
    pub master: OwnedFd,
    /// The program's process, which leads the terminal's session.
    pub child: Pid,
    /// The program's name, for a tab that has no other.
    pub name: String,
}

/// The shell the person signs in to: what `SHELL` names, which a
/// sign-in sets from the account, or the account's own entry.
fn shell() -> PathBuf {
    let named = std::env::var_os("SHELL").filter(|shell| !shell.is_empty()).map(PathBuf::from);
    let account =
        || sysapi::users::user_by_id(process::uid()).ok().flatten().map(|user| user.shell);
    named
        .or_else(account)
        .filter(|shell| !shell.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from(SHELL))
}

/// The name of the program at `path`: the last part of the path.
fn name_of(path: &OsStr) -> String {
    Path::new(path).file_name().unwrap_or(path).to_string_lossy().into_owned()
}

/// Starts what `launch` names on a new pseudo-terminal of `size`.
///
/// # Errors
///
/// When no pseudo-terminal is free, or the process cannot be made. A
/// program that cannot be run is found by its tab ending at once: the
/// child says why on the terminal before it ends.
pub fn start(launch: &Launch, size: WindowSize) -> io::Result<Started> {
    let (program, arguments) = match launch.command.as_deref() {
        Some([program, arguments @ ..]) => (program.clone(), arguments),
        _ => (shell().into_os_string(), &[][..]),
    };
    let name = name_of(&program);
    let mut command = Command::new(&program);
    command.args(arguments).env("TERM", TERM).env("COLORTERM", "truecolor");
    if let Some(folder) = launch.folder.as_deref().filter(|folder| folder.is_dir()) {
        command.current_dir(folder);
    }
    let Pty { master, terminal: slave, .. } = terminal::open_pty(Some(size))?;
    let number = number_of(&slave)?;
    fd::set_nonblocking(&master, true)?;
    let child = match process::fork()? {
        Fork::Child => run(&mut command, &name, master, slave),
        Fork::Parent(child) => child,
    };
    Ok(Started { terminal: number, master, child, name })
}

/// The file number (stat(2)'s st_ino) of a pseudo-terminal's side
/// `terminal`, by which the kernel names a process's terminal.
fn number_of(terminal: &OwnedFd) -> io::Result<u64> {
    Ok(File::from(terminal.try_clone()?).metadata()?.ino())
}

/// The child's side: takes the terminal as its own and runs the
/// program; ends with 127 when it cannot, having said why on the
/// terminal. A child of a process with one thread holds no lock
/// another thread took, so it may do what it likes before the program
/// runs.
fn run(command: &mut Command, name: &str, master: OwnedFd, slave: OwnedFd) -> ! {
    drop(master);
    if process::login_terminal(slave).is_ok() {
        // It returns only when the program cannot run.
        let why = command.exec();
        eprintln!("terminal: {name}: {why}");
    }
    process::exit_now(127)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pseudo_terminal_s_number_is_its_terminal_side_s() {
        let pty = terminal::open_pty(None).unwrap();
        let named = std::fs::metadata(&pty.path).unwrap().ino();
        assert_eq!(number_of(&pty.terminal).unwrap(), named);
    }

    #[test]
    fn a_program_is_named_by_the_last_part_of_its_path() {
        assert_eq!(name_of(OsStr::new("/system/commands/nukesh")), "nukesh");
        assert_eq!(name_of(OsStr::new("top")), "top");
    }
}
