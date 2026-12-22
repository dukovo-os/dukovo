// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `devbox enter` and `devbox run`: `podman exec` in a devbox, started
//! first if it is stopped, as the person or with `--root` as the
//! container's root.

use std::ffi::OsString;
use std::io::{self, IsTerminal};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};

use super::devbox_called;
use crate::containers::podman::{Podman, Store};
use crate::containers::rules::Caller;
use crate::util::{self, Fail, fail};

/// Root's home folder in every distribution's image. The devbox's own
/// `HOME` is the person's, where root's shell would leave files of root's.
const ROOT_HOME: &str = "/root";

/// The shell of an account whose `passwd` line names none.
const DEFAULT_SHELL: &str = "/bin/sh";

/// Who a command runs as in the devbox, and where.
struct Account {
    /// The account inside: the person's login, or `root`.
    user: String,
    root: bool,
    folder: PathBuf,
}

/// A devbox about to have a command executed in it.
struct Session {
    podman: Podman,
    account: Account,
}

/// Starts the devbox `name` if it is not running.
fn session(name: &str, root: bool) -> Result<Session, Fail> {
    let podman = Podman::ready(Store::Own)?;
    if devbox_called(&podman, name)?.state != "running" {
        podman.output(&["start", name])?;
    }
    let caller = Caller::current();
    let user = if root { "root".into() } else { util::user_name(caller.uid) };
    let home = caller.home.unwrap_or_else(|| ROOT_HOME.into());
    let current = std::env::current_dir().ok();
    let folder = folder(current.as_deref(), Path::new(&home));
    Ok(Session { podman, account: Account { user, root, folder } })
}

/// The folder to work in: the current one when it is in `home`, which the
/// devbox has at the same path, else `home`.
fn folder(current: Option<&Path>, home: &Path) -> PathBuf {
    current.filter(|current| current.starts_with(home)).unwrap_or(home).to_path_buf()
}

/// Podman's `exec` of `command` in the devbox `name`, with a terminal of
/// its own when `terminal`.
fn exec_words(
    name: &str,
    account: &Account,
    terminal: bool,
    command: &[OsString],
) -> Vec<OsString> {
    let Account { user, root, folder } = account;
    let mut words: Vec<OsString> = vec!["exec".into(), "--interactive".into()];
    if terminal {
        words.push("--tty".into());
    }
    words.push("--user".into());
    // By number for root, whatever the image calls that account.
    words.push(if *root { "0".into() } else { user.into() });
    words.push("--workdir".into());
    words.push(folder.into());
    words.extend(["--env", "TERM", "--env", "COLORTERM"].map(OsString::from));
    if *root {
        words.extend(["--env".into(), format!("HOME={ROOT_HOME}").into()]);
    }
    words.push(name.into());
    words.extend_from_slice(command);
    words
}

impl Session {
    /// Executes `command` with the caller's streams, and gives its exit
    /// status, or 128 and the signal that ended Podman, as a shell does.
    fn execute(&self, name: &str, command: &[OsString]) -> Result<i32, Fail> {
        let terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
        let status = self
            .podman
            .command(&exec_words(name, &self.account, terminal, command))
            .status()
            .map_err(|error| fail(format!("cannot run Podman: {error} (CTR-114)")))?;
        Ok(status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)))
    }
}

/// The shell `passwd`, an image's `/etc/passwd`, gives the account `user`.
fn shell_in<'a>(passwd: &'a str, user: &str) -> &'a str {
    let shell = passwd.lines().find_map(|line| {
        let mut fields = line.split(':');
        (fields.next() == Some(user)).then(|| fields.nth(5)).flatten()
    });
    shell.filter(|shell| !shell.is_empty()).unwrap_or(DEFAULT_SHELL)
}

/// A login shell in the devbox `name`.
pub(super) fn enter(name: &str, root: bool) -> Result<i32, Fail> {
    let session = session(name, root)?;
    let passwd = session.podman.output(&["exec", name, "cat", "/etc/passwd"])?;
    let shell = shell_in(&String::from_utf8_lossy(&passwd), &session.account.user).to_string();
    session.execute(name, &[shell.into(), "-l".into()])
}

/// `command` in the devbox `name`.
pub(super) fn run(name: &str, root: bool, command: &[OsString]) -> Result<i32, Fail> {
    session(name, root)?.execute(name, command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alice(root: bool) -> Account {
        Account {
            user: if root { "root" } else { "alice" }.into(),
            root,
            folder: "/users/alice/sub".into(),
        }
    }

    fn words(account: &Account, terminal: bool, command: &[&str]) -> Vec<OsString> {
        let command: Vec<OsString> = command.iter().map(OsString::from).collect();
        exec_words("cdev", account, terminal, &command)
    }

    #[test]
    fn a_person_works_as_themselves_with_a_terminal_only_on_one() {
        assert_eq!(
            words(&alice(false), true, &["/bin/bash", "-l"]),
            [
                "exec",
                "--interactive",
                "--tty",
                "--user",
                "alice",
                "--workdir",
                "/users/alice/sub",
                "--env",
                "TERM",
                "--env",
                "COLORTERM",
                "cdev",
                "/bin/bash",
                "-l",
            ]
        );
        let piped = words(&alice(false), false, &["id", "-u"]);
        assert!(!piped.iter().any(|word| word == "--tty"));
    }

    #[test]
    fn root_is_the_containers_root_with_roots_home() {
        assert_eq!(
            words(&alice(true), false, &["id"]),
            [
                "exec",
                "--interactive",
                "--user",
                "0",
                "--workdir",
                "/users/alice/sub",
                "--env",
                "TERM",
                "--env",
                "COLORTERM",
                "--env",
                "HOME=/root",
                "cdev",
                "id",
            ]
        );
    }

    #[test]
    fn the_work_is_in_the_current_folder_only_inside_home() {
        let home = Path::new("/users/alice");
        let at = |current: &str| folder(Some(Path::new(current)), home);
        assert_eq!(at("/users/alice/sub"), Path::new("/users/alice/sub"));
        assert_eq!(at("/users/alice"), home);
        assert_eq!(at("/users/alice2"), home);
        assert_eq!(at("/shared"), home);
        assert_eq!(folder(None, home), home);
    }

    #[test]
    fn the_shell_is_the_one_passwd_names() {
        let passwd = "root:x:0:0:root:/root:/bin/ash\nalice:x:1000:1000::/users/alice:/bin/bash\n\
                      bob:x:1001:1001::/users/bob:\n";
        assert_eq!(shell_in(passwd, "alice"), "/bin/bash");
        assert_eq!(shell_in(passwd, "root"), "/bin/ash");
        assert_eq!(shell_in(passwd, "bob"), "/bin/sh");
        assert_eq!(shell_in(passwd, "carol"), "/bin/sh");
    }
}
