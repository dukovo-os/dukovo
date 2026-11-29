// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A sandboxed app's way to the desktop (ADR 0841). A sandbox holds no
//! path to the desktop's socket. For a program whose bundle was given
//! `display`, started where the environment names a desktop, the runner
//! makes a listening socket in a folder of its own, which the sandbox
//! sees at [`AT`], and hands it to the window server with the bundle's
//! ID and whether it was given `clipboard.read` (`display::apps`). The
//! window server listens there from then on: whatever connects is that
//! app to it, with those grants, and nothing the app says of itself
//! changes that.
//!
//! The runner keeps its connection to the window server for as long as
//! the program runs. When it ends, the window server stops listening
//! at the app's socket, and the folder and the socket's name go.
//!
//! The folder lies beside the app's `/tmp`, not in it, as its
//! keyring's does: the app reaches the socket and can neither replace
//! it nor lead the runner elsewhere through a link.
//!
//! Where to start when an app shows no window: the runner says on the
//! standard error why it handed nothing over ("no windows: ..."). When
//! it says nothing, the program has WAYLAND_DISPLAY, and its toolkit's
//! own messages say what it made of it; the desktop says on its
//! standard error when it turned a program away.

use std::ffi::OsStr;
use std::io::Read;
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use display::apps::{Answer, Ask, LINE_MAX, SUFFIX, socket_named};

use crate::deadline::Deadline;

/// The socket's name in its folder.
const SOCKET: &str = "wayland-0";

/// Where an app's programs find the desktop: the folder's path in the
/// view, which only Dukovo's sandbox builds.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub const AT: &str = "system/live/desktop";

/// How long the window server has to answer. It answers between two
/// frames; one that takes this long does not run.
const PATIENCE: Duration = Duration::from_secs(5);

/// An app's way to the desktop for one run. Dropping it ends the
/// runner's connection, so that the window server stops listening for
/// the app's programs, and takes the folder and the socket's name away.
#[derive(Debug)]
pub struct Shown {
    folder: String,
    /// The connection the window server follows the run by.
    held: Option<UnixStream>,
}

impl Shown {
    /// The folder the sandbox sees at [`AT`].
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// What the program's environment says to find the desktop: the
    /// socket by its whole path, which needs no XDG_RUNTIME_DIR.
    pub fn environment() -> String {
        format!("WAYLAND_DISPLAY=/{AT}/{SOCKET}")
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        drop(self.held.take());
        let _ = std::fs::remove_file(format!("{}/{SOCKET}", self.folder));
        let _ = std::fs::remove_dir(&self.folder);
    }
}

/// The socket for runners of the desktop the environment `caller`
/// names, as programs find a desktop (`display::apps::socket_named`).
/// `None` when it names none.
pub fn runners_socket(caller: &[(String, String)]) -> Option<PathBuf> {
    let said = |name: &str| {
        let found = caller.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| OsStr::new(value))
    };
    let desktop = socket_named(said("WAYLAND_DISPLAY"), said("XDG_RUNTIME_DIR"))?;
    let mut runners = desktop.into_os_string();
    runners.push(SUFFIX);
    Some(PathBuf::from(runners))
}

/// The window server's answer on `stream`, one line, if it comes
/// within `patience`.
fn answer(stream: &UnixStream, patience: Duration) -> Result<Answer, String> {
    let gone = "the desktop did not answer";
    // Radix's Unix sockets take no SO_RCVTIMEO: the wait is by poll.
    let mut timed = Deadline::new(stream, patience).map_err(|err| err.to_string())?;
    let mut line = Vec::new();
    let mut bytes = [0u8; LINE_MAX];
    while !line.contains(&b'\n') {
        match timed.read(&mut bytes) {
            Ok(read) if read > 0 && line.len() + read <= LINE_MAX => {
                line.extend_from_slice(&bytes[..read]);
            }
            _ => return Err(gone.into()),
        }
    }
    std::str::from_utf8(&line).ok().and_then(Answer::parse).ok_or_else(|| gone.into())
}

/// Makes the socket of the app `id` in `folder`, which the caller made
/// as theirs alone, mode 0700, and hands it to the window server that
/// listens for runners at `runners`, saying whether the app
/// `reads_clipboard`.
///
/// # Errors
///
/// Why the app has no way to the desktop: no window server listens
/// there, or it refused, in its words. The folder is gone then.
pub fn hand_over(
    folder: String,
    id: &str,
    reads_clipboard: bool,
    runners: &Path,
) -> Result<Shown, String> {
    // From here on the folder goes with this, however this ends.
    let mut shown = Shown { folder, held: None };
    let path = format!("{}/{SOCKET}", shown.folder);
    let ask = Ask { id: id.into(), reads_clipboard };
    let line = ask.line().ok_or_else(|| format!("{id} is no ID the desktop takes"))?;
    let listener = UnixListener::bind(&path).map_err(|err| format!("{path}: {err}"))?;
    let stream = UnixStream::connect(runners)
        .map_err(|err| format!("the desktop is not reached at {}: {err}", runners.display()))?;
    sysapi::net::send_with_fds(&stream, line.as_bytes(), &[listener.as_fd()])
        .map_err(|err| format!("the desktop was not told: {err}"))?;
    match answer(&stream, PATIENCE)? {
        Answer::Ok => {
            shown.held = Some(stream);
            Ok(shown)
        }
        Answer::Refused(why) => Err(format!("the desktop refused: {why}")),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::fd::OwnedFd;
    use std::os::unix::fs::DirBuilderExt;

    use super::*;

    /// A folder of the test's own, with a folder for an app's socket in
    /// it and a stand-in window server listening for runners.
    struct Scratch {
        root: PathBuf,
        runners: UnixListener,
    }

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let root =
                std::env::temp_dir().join(format!("bundle-desktop-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
            let runners = UnixListener::bind(root.join("wayland-0.apps")).unwrap();
            Scratch { root, runners }
        }

        fn runners(&self) -> PathBuf {
            self.root.join("wayland-0.apps")
        }

        /// A folder for one app's socket, as the runner makes it.
        fn folder(&self) -> String {
            let folder = self.root.join(".app-org.example.notes.display-1");
            std::fs::DirBuilder::new().mode(0o700).create(&folder).unwrap();
            folder.to_str().unwrap().to_owned()
        }

        /// Answers the next runner with `answer`, as the window server
        /// does: what it said, the socket it brought, and its connection.
        fn serve(&self, answer: &'static str) -> std::thread::JoinHandle<Served> {
            let runners = self.runners.try_clone().unwrap();
            std::thread::spawn(move || {
                let (mut runner, _) = runners.accept().unwrap();
                let (mut bytes, mut brought) = ([0u8; LINE_MAX], Vec::new());
                let read = sysapi::net::receive_with_fds(&runner, &mut bytes, &mut brought, 1);
                let said = String::from_utf8_lossy(&bytes[..read.unwrap()]).into_owned();
                runner.write_all(answer.as_bytes()).unwrap();
                Served { said, brought: brought.pop(), runner }
            })
        }
    }

    /// What the stand-in window server has of a runner.
    struct Served {
        said: String,
        brought: Option<OwnedFd>,
        runner: UnixStream,
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect()
    }

    #[test]
    fn the_runners_socket_lies_beside_the_desktop_the_environment_names() {
        let named =
            pairs(&[("XDG_RUNTIME_DIR", "/tmp/runtime-1000"), ("WAYLAND_DISPLAY", "wayland-1")]);
        assert_eq!(runners_socket(&named), Some("/tmp/runtime-1000/wayland-1.apps".into()));
        // A whole path, as an elevated program has it.
        let whole =
            pairs(&[("WAYLAND_DISPLAY", "/system/live/authd/tmp/1000/runtime-1000/wayland-0")]);
        let beside = "/system/live/authd/tmp/1000/runtime-1000/wayland-0.apps";
        assert_eq!(runners_socket(&whole), Some(beside.into()));
        // No desktop.
        assert_eq!(runners_socket(&pairs(&[("XDG_RUNTIME_DIR", "/tmp/runtime-1000")])), None);
        assert_eq!(runners_socket(&pairs(&[("WAYLAND_DISPLAY", "wayland-0")])), None);
    }

    #[test]
    fn the_window_server_gets_the_app_s_socket_with_its_id_and_grant() {
        let scratch = Scratch::new("handed");
        let folder = scratch.folder();
        let serving = scratch.serve("ok\n");
        let shown =
            hand_over(folder.clone(), "org.example.notes", true, &scratch.runners()).unwrap();
        let served = serving.join().unwrap();
        assert_eq!(served.said, "app org.example.notes clipboard.read\n");
        // What it brought listens where the app's programs connect.
        let brought = UnixListener::from(served.brought.unwrap());
        let _program = UnixStream::connect(format!("{folder}/wayland-0")).unwrap();
        assert!(brought.accept().is_ok());
        assert_eq!(shown.folder(), folder);
        assert_eq!(Shown::environment(), "WAYLAND_DISPLAY=/system/live/desktop/wayland-0");
        // The run's end is the connection's, and nothing is left.
        drop(shown);
        let mut end = [0u8; 1];
        assert_eq!((&served.runner).read(&mut end).unwrap(), 0);
        assert!(!Path::new(&folder).exists());
    }

    #[test]
    fn a_desktop_that_does_not_answer_in_time_is_not_waited_for() {
        let (runner, desktop) = UnixStream::pair().unwrap();
        let started = std::time::Instant::now();
        let waited = answer(&runner, Duration::from_millis(50));
        assert_eq!(waited.unwrap_err(), "the desktop did not answer");
        assert!(started.elapsed() >= Duration::from_millis(50));
        // One that answers in time is heard, in two parts too.
        let answering = std::thread::spawn(move || {
            (&desktop).write_all(b"refused too many ").unwrap();
            std::thread::sleep(Duration::from_millis(20));
            (&desktop).write_all(b"apps show windows\n").unwrap();
            desktop
        });
        let heard = answer(&runner, Duration::from_secs(5));
        assert_eq!(heard, Ok(Answer::Refused("too many apps show windows".into())));
        drop(answering.join().unwrap());
    }

    #[test]
    fn a_desktop_that_refuses_or_is_not_there_leaves_nothing() {
        let scratch = Scratch::new("refused");
        let folder = scratch.folder();
        let serving = scratch.serve("refused too many apps show windows\n");
        let refused = hand_over(folder.clone(), "org.example.notes", false, &scratch.runners());
        assert_eq!(refused.unwrap_err(), "the desktop refused: too many apps show windows");
        assert_eq!(serving.join().unwrap().said, "app org.example.notes\n");
        assert!(!Path::new(&folder).exists());
        // One that hangs up, and one that is not there.
        let folder = scratch.folder();
        let runners = scratch.runners.try_clone().unwrap();
        let hanging_up = std::thread::spawn(move || drop(runners.accept().unwrap()));
        let hung_up = hand_over(folder.clone(), "org.example.notes", false, &scratch.runners());
        hanging_up.join().unwrap();
        assert_eq!(hung_up.unwrap_err(), "the desktop did not answer");
        assert!(!Path::new(&folder).exists());
        let folder = scratch.folder();
        let nowhere = scratch.root.join("wayland-9.apps");
        let unreached = hand_over(folder.clone(), "org.example.notes", false, &nowhere);
        assert!(unreached.unwrap_err().starts_with("the desktop is not reached at "));
        assert!(!Path::new(&folder).exists());
    }
}
