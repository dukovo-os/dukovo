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
//! The runner connects to the window server itself ([`beside`]), as far as
//! any program of its account may: at a desktop its person started at a
//! console. The desktop of a screen session takes apps from root alone,
//! and there authd connects for the runner it started, and writes which
//! app it is of before it hands the connection over ([`from_authd`], ADR
//! 1098).
//!
//! The runner keeps its connection to the window server for as long as
//! the program runs. When it ends, the window server stops listening
//! at the app's socket, and the folder and the socket's name go.
//!
//! A window server ends before the program does when `desktop` starts
//! another in its place, as after an update of windowd (ADR 0847). The
//! runner keeps the app's socket open beside its connection, so a
//! thread of its own, which waits in `poll` for the connection's end,
//! brings the socket to the window server that listens for runners
//! next, with the same words (ADR 0866). What the app's programs
//! connect meanwhile waits at the socket, and is that app to the new
//! window server as it was to the old. A runner that finds no window
//! server within [`FIND`]'s time lets the socket go: the desktop has
//! ended, and the program runs on without one.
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
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use accounts::request::Request;
use display::apps::{Answer, Ask, LINE_MAX, SUFFIX, socket_named};
use sysapi::poll::{self, PollFd};

use crate::elevate;

/// The socket's name in its folder.
const SOCKET: &str = "wayland-0";

/// Where an app's programs find the desktop: the folder's path in the
/// view, which only Dukovo's sandbox builds.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub const AT: &str = "system/live/desktop";

/// How long the window server has to answer. It answers between two
/// frames; one that takes this long does not run.
const PATIENCE: Duration = Duration::from_secs(5);

/// How long a runner looks for the window server started in the place
/// of the one that went, and how long it waits between two tries.
#[derive(Clone, Copy, Debug)]
struct Find {
    within: Duration,
    every: Duration,
}

/// As long as windowd waits for the windows of a session it puts back
/// (ADR 0848).
const FIND: Find = Find { within: Duration::from_secs(30), every: Duration::from_millis(250) };

/// An app's way to the desktop for one run. Dropping it ends the
/// runner's connection, so that the window server stops listening for
/// the app's programs, and takes the folder and the socket's name away.
#[derive(Debug)]
pub struct Shown {
    folder: String,
    /// The thread that follows the window server for the run, and the
    /// runner's end of the pair it waits on: a byte lets it start, and
    /// the end's closing ends it.
    following: Option<(UnixStream, JoinHandle<()>)>,
}

impl Shown {
    /// The folder the sandbox sees at [`AT`].
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// Starts following the window server, to bring the app's socket to
    /// the one started in its place if it ends: once the runner opens
    /// nothing more of its own while the app runs, as the thread opens
    /// a connection then (see the keyring's notes).
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub fn follow(&self) {
        if let Some((run, _)) = &self.following {
            let _ = (&*run).write_all(&[1]);
        }
    }

    /// What the program's environment says to find the desktop: the
    /// socket by its whole path, which needs no XDG_RUNTIME_DIR.
    pub fn environment() -> String {
        format!("WAYLAND_DISPLAY=/{AT}/{SOCKET}")
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        // The thread holds the connection, and lets it go as it ends.
        if let Some((run, following)) = self.following.take() {
            drop(run);
            let _ = following.join();
        }
        let _ = std::fs::remove_file(format!("{}/{SOCKET}", self.folder));
        let _ = std::fs::remove_dir(&self.folder);
    }
}

/// What a wait ended with.
#[derive(Debug, PartialEq, Eq)]
enum Came {
    /// The window server said something, or its connection ended.
    Desktop,
    /// The run ended, or the runner said to start.
    Run,
    /// Neither, by the time.
    Time,
}

/// Waits until `desktop` or `run` has something to read or has closed,
/// or `until` has come: for as long as it takes with no time, and for
/// the time alone with neither.
fn waited(desktop: Option<&UnixStream>, run: Option<&UnixStream>, until: Option<Instant>) -> Came {
    loop {
        let left = until.map(|until| until.saturating_duration_since(Instant::now()));
        if left.is_some_and(|left| left.is_zero()) {
            return Came::Time;
        }
        let mut fds =
            [desktop, run].map(|stream| PollFd::optional(stream.map(AsFd::as_fd), libc::POLLIN));
        match poll::poll(&mut fds, left) {
            Ok(0) => {}
            Ok(_) if fds[1].revents() != 0 => return Came::Run,
            Ok(_) => return Came::Desktop,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            // Nothing can be waited for: the run goes on unfollowed.
            Err(_) => return Came::Run,
        }
    }
}

/// Makes a runner's connection to the window server that takes apps now,
/// or says why there is none.
pub type Connect = Box<dyn Fn() -> Result<UnixStream, String> + Send>;

/// The runner's own connection, to the window server that takes runners at
/// `runners`.
pub fn at(runners: PathBuf) -> Connect {
    Box::new(move || {
        UnixStream::connect(&runners)
            .map_err(|err| format!("the desktop is not reached at {}: {err}", runners.display()))
    })
}

/// The one authd makes for a runner it started in a screen session.
pub fn from_authd() -> Connect {
    Box::new(|| {
        elevate::ask_for(&Request::AppDesktop).map(UnixStream::from).map_err(|why| why.message)
    })
}

/// What a window server is told of an app, and what it is told again
/// when another is started in its place.
struct Told {
    /// The app's ID, for what the runner says of it.
    id: String,
    /// The line a window server started later is told: the ID and the
    /// grant.
    line: String,
    /// The app's socket, which each window server listens at in turn.
    listener: UnixListener,
    /// The way to the window server there is.
    connect: Connect,
    /// The connection the window server follows the run by.
    held: UnixStream,
}

impl Told {
    /// Waits for the run's end on `run`, whose first byte says that the
    /// program runs. Each time the window server's connection ends
    /// first, brings the socket to the next one.
    fn follow(mut self, run: &UnixStream, find: Find) {
        // Dropped before the program started: there is no run.
        let mut started = [0u8; 1];
        if !matches!((&*run).read(&mut started), Ok(1)) {
            return;
        }
        loop {
            if waited(Some(&self.held), Some(run), None) == Came::Run {
                return;
            }
            // A window server says nothing after its answer: what comes
            // is its end.
            let mut said = [0u8; LINE_MAX];
            match (&self.held).read(&mut said) {
                Ok(read) if read > 0 => continue,
                Err(error)
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
                {
                    continue;
                }
                _ => {}
            }
            match self.again(run, find) {
                Ok(Some(held)) => self.held = held,
                Ok(None) => return,
                Err(why) => {
                    eprintln!("bundle: {}: no windows from now on: {why}", self.id);
                    return;
                }
            }
        }
    }

    /// Brings the socket to the window server that listens for runners
    /// now, trying for `find`'s time: its connection, or `None` if the
    /// run ended first.
    ///
    /// # Errors
    ///
    /// Why the app has no way to a desktop any more: none was started,
    /// or the one that was refused, in its words.
    fn again(&self, run: &UnixStream, find: Find) -> Result<Option<UnixStream>, String> {
        let until = Instant::now() + find.within;
        loop {
            // The socket for runners is `desktop`'s to keep (ADR 0847):
            // a connection waits there for the window server it starts,
            // and so does the answer.
            if let Ok(stream) = (self.connect)()
                && self.tell(&stream, &self.line).is_ok()
            {
                let left = until.saturating_duration_since(Instant::now());
                match answer(&stream, left, Some(run)) {
                    Ok(Answer::Ok) => return Ok(Some(stream)),
                    Ok(Answer::Refused(why)) => return Err(format!("the desktop refused: {why}")),
                    Err(_) => {}
                }
            }
            let next = (Instant::now() + find.every).min(until);
            if waited(None, Some(run), Some(next)) == Came::Run {
                return Ok(None);
            }
            if Instant::now() >= until {
                return Err("no window server was started in the place of the one that went".into());
            }
        }
    }

    /// Hands the socket to the window server at the other end of
    /// `stream`, with `line`.
    fn tell(&self, stream: &UnixStream, line: &str) -> std::io::Result<()> {
        sysapi::net::send_with_fds(stream, line.as_bytes(), &[self.listener.as_fd()])
    }
}

/// The way to the desktop the environment `caller` names, as programs find
/// a desktop (`display::apps::socket_named`): its socket for runners.
/// `None` when it names none.
pub fn beside(caller: &[(String, String)]) -> Option<Connect> {
    runners_socket(caller).map(at)
}

fn runners_socket(caller: &[(String, String)]) -> Option<PathBuf> {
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
/// within `patience`, and before `run`, if there is one, has anything
/// to read or closes.
fn answer(
    stream: &UnixStream,
    patience: Duration,
    run: Option<&UnixStream>,
) -> Result<Answer, String> {
    let gone = "the desktop did not answer";
    // Radix's Unix sockets take no SO_RCVTIMEO: the wait is by poll.
    stream.set_nonblocking(true).map_err(|err| err.to_string())?;
    let until = Instant::now() + patience;
    let mut line = Vec::new();
    let mut bytes = [0u8; LINE_MAX];
    while !line.contains(&b'\n') {
        match (&*stream).read(&mut bytes) {
            Ok(read) if read > 0 && line.len() + read <= LINE_MAX => {
                line.extend_from_slice(&bytes[..read]);
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                if waited(Some(stream), run, Some(until)) != Came::Desktop {
                    return Err(gone.into());
                }
            }
            _ => return Err(gone.into()),
        }
    }
    std::str::from_utf8(&line).ok().and_then(Answer::parse).ok_or_else(|| gone.into())
}

/// Makes the socket of the app `ask` names in `folder`, which the caller
/// made as theirs alone, mode 0700, and hands it to the window server that
/// `connect` connects to, saying `ask`. The socket is brought to each
/// window server started in that one's place once the run is followed
/// ([`Shown::follow`]).
///
/// # Errors
///
/// Why the app has no way to the desktop: no window server listens
/// there, or it refused, in its words. The folder is gone then.
pub fn hand_over(folder: String, ask: &Ask, connect: Connect) -> Result<Shown, String> {
    hand_over_within(folder, ask, connect, FIND)
}

/// [`hand_over`], with the time a later window server is looked for.
fn hand_over_within(
    folder: String,
    ask: &Ask,
    connect: Connect,
    find: Find,
) -> Result<Shown, String> {
    // From here on the folder goes with this, however this ends.
    let mut shown = Shown { folder, following: None };
    let path = format!("{}/{SOCKET}", shown.folder);
    let no_id = || format!("{} is no ID the desktop takes", ask.id);
    let line = ask.line().ok_or_else(no_id)?;
    // A window server started later finds an app that was started long ago.
    let again = Ask { quiet: false, ..ask.clone() }.line().ok_or_else(no_id)?;
    let listener = UnixListener::bind(&path).map_err(|err| format!("{path}: {err}"))?;
    let held = connect()?;
    let told = Told { id: ask.id.clone(), line: again, listener, connect, held };
    told.tell(&told.held, &line).map_err(|err| format!("the desktop was not told: {err}"))?;
    match answer(&told.held, PATIENCE, None)? {
        Answer::Ok => {}
        Answer::Refused(why) => return Err(format!("the desktop refused: {why}")),
    }
    let failed = |err: std::io::Error| format!("following the desktop: {err}");
    let (run, runs) = UnixStream::pair().map_err(failed)?;
    let following = std::thread::Builder::new()
        .name("desktop".into())
        .spawn(move || told.follow(&runs, find))
        .map_err(failed)?;
    shown.following = Some((run, following));
    Ok(shown)
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::fd::OwnedFd;
    use std::os::unix::fs::DirBuilderExt;
    use std::path::Path;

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

        /// The way to the stand-in window server.
        fn runners(&self) -> Connect {
            at(self.root.join("wayland-0.apps"))
        }

        /// A folder for one app's socket, as the runner makes it.
        fn folder(&self) -> String {
            let folder = self.root.join(".app-notes.display-1");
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

    fn ask(id: &str, reads_clipboard: bool) -> Ask {
        Ask { id: id.into(), reads_clipboard, quiet: false }
    }

    fn notes(reads_clipboard: bool) -> Ask {
        ask("org.example.notes", reads_clipboard)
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
        let shown = hand_over(folder.clone(), &notes(true), scratch.runners()).unwrap();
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
        let waited = answer(&runner, Duration::from_millis(50), None);
        assert_eq!(waited.unwrap_err(), "the desktop did not answer");
        assert!(started.elapsed() >= Duration::from_millis(50));
        // One that answers in time is heard, in two parts too.
        let answering = std::thread::spawn(move || {
            (&desktop).write_all(b"refused too many ").unwrap();
            std::thread::sleep(Duration::from_millis(20));
            (&desktop).write_all(b"apps show windows\n").unwrap();
            desktop
        });
        let heard = answer(&runner, Duration::from_secs(5), None);
        assert_eq!(heard, Ok(Answer::Refused("too many apps show windows".into())));
        drop(answering.join().unwrap());
    }

    /// The time a test's runner looks for a window server.
    const SOON: Find = Find { within: Duration::from_secs(20), every: Duration::from_millis(20) };

    impl Scratch {
        /// Waits until nothing listens at the app's socket in `folder`,
        /// hanging up meanwhile on each runner that connects, as a
        /// desktop that ends does: what a runner sent is the socket,
        /// which is open for as long as its message waits here.
        fn let_go(&self, folder: &str) {
            self.runners.set_nonblocking(true).unwrap();
            let until = std::time::Instant::now() + Duration::from_secs(20);
            while UnixStream::connect(format!("{folder}/wayland-0")).is_ok() {
                assert!(std::time::Instant::now() < until, "the socket still listens");
                while self.runners.accept().is_ok() {}
                std::thread::sleep(Duration::from_millis(10));
            }
            self.runners.set_nonblocking(false).unwrap();
        }
    }

    #[test]
    fn the_socket_is_brought_to_the_window_server_started_in_another_s_place() {
        let scratch = Scratch::new("again");
        let folder = scratch.folder();
        let serving = scratch.serve("ok\n");
        let id = "org.example.notes";
        let shown =
            hand_over_within(folder.clone(), &ask(id, true), scratch.runners(), SOON).unwrap();
        let first = serving.join().unwrap();
        shown.follow();
        // The window server ends, and its socket and connection with
        // it. A program of the app that connects meanwhile waits at the
        // app's socket.
        drop(first);
        let program = UnixStream::connect(format!("{folder}/wayland-0")).unwrap();
        // The next one is told the same, and is brought the same socket.
        let second = scratch.serve("ok\n").join().unwrap();
        assert_eq!(second.said, "app org.example.notes clipboard.read\n");
        let brought = UnixListener::from(second.brought.unwrap());
        let (mut waiting, _) = brought.accept().unwrap();
        (&program).write_all(b"hello").unwrap();
        let mut said = [0u8; 5];
        waiting.read_exact(&mut said).unwrap();
        assert_eq!(&said, b"hello");
        // And the one after it.
        drop((brought, second.runner));
        let third = scratch.serve("ok\n").join().unwrap();
        assert_eq!(third.said, "app org.example.notes clipboard.read\n");
        // The run's end is the connection's, and nothing is left. A
        // runner that ends before it has read the answer hangs up with
        // the answer unread, which the other end is told as a reset.
        drop(shown);
        let mut end = [0u8; 1];
        match (&third.runner).read(&mut end) {
            Ok(read) => assert_eq!(read, 0),
            Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset),
        }
        assert!(!Path::new(&folder).exists());
    }

    #[test]
    fn a_runner_that_is_not_following_yet_brings_nothing() {
        let scratch = Scratch::new("unfollowed");
        let folder = scratch.folder();
        let serving = scratch.serve("ok\n");
        let id = "org.example.notes";
        let shown = hand_over_within(folder, &ask(id, false), scratch.runners(), SOON).unwrap();
        drop(serving.join().unwrap());
        // Until the program runs, the runner opens nothing: no
        // connection comes.
        scratch.runners.set_nonblocking(true).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(scratch.runners.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
        // Nor does one once the run has ended.
        drop(shown);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(scratch.runners.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    }

    #[test]
    fn a_runner_lets_the_socket_go_when_no_window_server_comes_or_it_refuses() {
        let scratch = Scratch::new("none");
        let id = "org.example.notes";
        // None answers in the time.
        let brief = Find { within: Duration::from_millis(200), every: Duration::from_millis(20) };
        let folder = scratch.folder();
        let serving = scratch.serve("ok\n");
        let shown =
            hand_over_within(folder.clone(), &ask(id, false), scratch.runners(), brief).unwrap();
        shown.follow();
        drop(serving.join().unwrap());
        scratch.let_go(&folder);
        drop(shown);
        assert!(!Path::new(&folder).exists());
        // One comes and refuses.
        let folder = scratch.folder();
        let serving = scratch.serve("ok\n");
        let shown =
            hand_over_within(folder.clone(), &ask(id, false), scratch.runners(), SOON).unwrap();
        shown.follow();
        drop(serving.join().unwrap());
        drop(scratch.serve("refused too many apps show windows\n").join().unwrap());
        scratch.let_go(&folder);
        drop(shown);
    }

    #[test]
    fn a_run_that_ends_while_a_window_server_is_looked_for_is_not_held_up() {
        let scratch = Scratch::new("ended");
        let folder = scratch.folder();
        let serving = scratch.serve("ok\n");
        let id = "org.example.notes";
        let shown = hand_over_within(folder, &ask(id, false), scratch.runners(), FIND).unwrap();
        shown.follow();
        drop(serving.join().unwrap());
        // The runner now waits for an answer no one gives.
        let (_asking, _) = scratch.runners.accept().unwrap();
        let started = std::time::Instant::now();
        drop(shown);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_desktop_that_refuses_or_is_not_there_leaves_nothing() {
        let scratch = Scratch::new("refused");
        let folder = scratch.folder();
        let serving = scratch.serve("refused too many apps show windows\n");
        let refused = hand_over(folder.clone(), &notes(false), scratch.runners());
        assert_eq!(refused.unwrap_err(), "the desktop refused: too many apps show windows");
        assert_eq!(serving.join().unwrap().said, "app org.example.notes\n");
        assert!(!Path::new(&folder).exists());
        // One that hangs up, and one that is not there.
        let folder = scratch.folder();
        let runners = scratch.runners.try_clone().unwrap();
        let hanging_up = std::thread::spawn(move || drop(runners.accept().unwrap()));
        let hung_up = hand_over(folder.clone(), &notes(false), scratch.runners());
        hanging_up.join().unwrap();
        // It hung up before the runner's words reached it, or after.
        let why = hung_up.unwrap_err();
        let told = why == "the desktop did not answer";
        assert!(told || why.starts_with("the desktop was not told: "), "{why}");
        assert!(!Path::new(&folder).exists());
        let folder = scratch.folder();
        let nowhere = at(scratch.root.join("wayland-9.apps"));
        let unreached = hand_over(folder.clone(), &notes(false), nowhere);
        assert!(unreached.unwrap_err().starts_with("the desktop is not reached at "));
        assert!(!Path::new(&folder).exists());
    }
}
