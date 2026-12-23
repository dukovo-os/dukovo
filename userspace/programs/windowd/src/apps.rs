// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sockets that bundles' programs come through (ADR 0841).
//!
//! A bundle's program runs in a sandbox that holds no path to the
//! desktop's socket. The runner of one that was given `display` binds a
//! socket in a folder of its own, which the sandbox sees, and brings it
//! to windowd's socket for runners, with the bundle's ID and its grants
//! (`display::apps`). windowd then listens at the app's socket beside
//! its own, and a program that connects there is that app, whatever it
//! says of itself.
//!
//! The runners' socket lies beside the desktop's, and a sandbox does not
//! reach it, so no app names itself. In a screen session no other program
//! of the person's does either: windowd takes root's connections alone
//! ([`Apps::hear`]'s `may_bring`). authd(8), which starts each app's
//! runner, makes the runner's connection, writes on it which app that
//! runner is of, and hands it over, and windowd takes no other app from it
//! (ADR 1098). In a desktop that a person started at a console with
//! desktop(1), the socket is in a folder that is theirs alone, and a
//! runner is any program they run with their own access.
//!
//! A runner's connection lasts as long as its app does, and when it ends,
//! windowd stops listening at that app's socket.

use std::io::{self, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;

use display::apps::{Answer, Ask, LINE_MAX, Noted};
use sysapi::net;

use crate::clients::{App, Who};

/// How many runners are connected at most, and so how many apps'
/// sockets windowd listens at: each takes two places of the list
/// windowd waits on.
pub const APPS_MAX: usize = 64;

/// A runner's connection.
#[derive(Debug)]
struct Runner {
    stream: UnixStream,
    /// What it has written of its line.
    line: Vec<u8>,
    /// The app authd noted on the connection before the runner had it.
    noted: Option<Noted>,
    /// The socket that came with its line.
    brought: Option<OwnedFd>,
    /// Its app's socket and the app, once windowd listens there.
    serving: Option<(UnixListener, Arc<App>)>,
}

/// One of the sockets [`Apps`] waits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waited {
    /// The socket runners connect to.
    Runners,
    /// The connection of the runner at this place.
    Line(usize),
    /// The socket of the app of the runner at this place.
    App(usize),
}

/// The runners, and the apps' sockets they brought.
#[derive(Debug)]
pub struct Apps {
    listener: UnixListener,
    runners: Vec<Runner>,
}

/// Whether the program `who` may bring an app's socket, in the desktop of
/// a screen session or in one started with desktop(1). In a session
/// only root's may: authd, for the runners it started, and root's own
/// apps. The person's programs would pass for any app there.
pub fn may_bring(who: &Who, in_session: bool) -> bool {
    !in_session || who.user == 0
}

/// Why a runner is let go of, as it is told.
fn refused(why: &str) -> Answer {
    Answer::Refused(why.to_owned())
}

/// Tells `stream`'s runner `answer`. An answer is a line of a few
/// bytes, which a socket nobody has written to takes whole or not at
/// all, and a runner that is gone is found gone by the next read.
fn tell(mut stream: &UnixStream, answer: &Answer) {
    let _ = stream.write_all(answer.line().as_bytes());
}

impl Runner {
    /// Reads what the runner wrote. Returns whether it stays: one that
    /// closed its connection, wrote what is no line of a runner's, or
    /// wrote again after its line does not.
    fn hear(&mut self) -> bool {
        let mut bytes = [0u8; LINE_MAX];
        loop {
            let mut passed = Vec::new();
            match net::receive_with_fds(&self.stream, &mut bytes, &mut passed, 1) {
                Ok(0) => return false,
                // Its line said all a runner has to say.
                Ok(_) if self.serving.is_some() => return false,
                Ok(read) => {
                    self.brought = self.brought.take().or_else(|| passed.pop());
                    self.line.extend_from_slice(&bytes[..read]);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => return false,
            }
            self.take_noted();
            if self.line.len() > LINE_MAX {
                tell(&self.stream, &refused("a runner says one line"));
                return false;
            }
        }
        if self.serving.is_some() || !self.line.contains(&b'\n') {
            return true;
        }
        match self.serve() {
            Ok(()) => {
                tell(&self.stream, &Answer::Ok);
                true
            }
            Err(why) => {
                tell(&self.stream, &refused(why));
                false
            }
        }
    }

    /// Takes the line authd wrote off what was read, once it is whole. It
    /// is the first there is: a later one is the runner's.
    fn take_noted(&mut self) {
        if self.noted.is_some() {
            return;
        }
        let Some(end) = self.line.iter().position(|&byte| byte == b'\n') else { return };
        self.noted = core::str::from_utf8(&self.line[..end]).ok().and_then(Noted::parse);
        if self.noted.is_some() {
            self.line.drain(..=end);
        }
    }

    /// Takes the runner's line, which is whole, and the socket it
    /// brought as its app's.
    fn serve(&mut self) -> Result<(), &'static str> {
        let line = core::mem::take(&mut self.line);
        let asked = core::str::from_utf8(&line).ok().and_then(Ask::parse);
        let asked = asked.ok_or("a runner says `app ID` and its grants")?;
        if self.noted.as_ref().is_some_and(|noted| noted.0 != asked.id) {
            return Err("authd started that runner for another app");
        }
        let socket = self.brought.take().ok_or("no socket came with the line")?;
        let socket = UnixListener::from(socket);
        socket.set_nonblocking(true).map_err(|_| "the app's socket could not be waited on")?;
        let app = App { id: asked.id, reads_clipboard: asked.reads_clipboard, quiet: asked.quiet };
        self.serving = Some((socket, Arc::new(app)));
        Ok(())
    }

    /// The programs that connected to the runner's app's socket, into
    /// `came`. Returns whether the runner stays: one whose socket takes
    /// no connection, as one that is not a listening socket, does not.
    fn accept(&self, came: &mut Vec<(UnixStream, Arc<App>)>) -> bool {
        let Some((socket, app)) = &self.serving else { return true };
        loop {
            match socket.accept() {
                Ok((stream, _)) => came.push((stream, app.clone())),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return true,
                // A program that connected and went before it was taken
                // in: the socket is as good as before.
                Err(error) if error.kind() == io::ErrorKind::ConnectionAborted => {}
                Err(_) => return false,
            }
        }
    }
}

impl Apps {
    /// The apps of the runners that connect to `listener`.
    ///
    /// # Errors
    ///
    /// What fcntl(2) fails with.
    pub fn new(listener: UnixListener) -> io::Result<Apps> {
        listener.set_nonblocking(true)?;
        Ok(Apps { listener, runners: Vec::new() })
    }

    /// Each socket that is waited on, in the order of
    /// [`Apps::waited_on`].
    fn waited(&self) -> impl Iterator<Item = Waited> {
        let runners = self.runners.iter().enumerate().flat_map(|(at, runner)| {
            [Some(Waited::Line(at)), runner.serving.is_some().then_some(Waited::App(at))]
        });
        core::iter::once(Waited::Runners).chain(runners.flatten())
    }

    /// What to wait on, in an order that holds until [`Apps::hear`]
    /// runs.
    pub fn waited_on(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        self.waited().map(|waited| match waited {
            Waited::Runners => self.listener.as_fd(),
            Waited::Line(at) => self.runners[at].stream.as_fd(),
            // Only a runner that serves has an app's socket waited on.
            Waited::App(at) => {
                self.runners[at].serving.as_ref().map_or(self.listener.as_fd(), |(s, _)| s.as_fd())
            }
        })
    }

    /// Hears the sockets whose places in [`Apps::waited_on`] `spoke`
    /// names: runners that connect, what a runner wrote, and programs
    /// that connect to an app's socket. `may_bring` says whether the
    /// program at the other end of a connection may bring an app's
    /// socket. Returns the programs that came through an app's socket,
    /// each with its app.
    pub fn hear(
        &mut self,
        spoke: impl IntoIterator<Item = usize>,
        may_bring: impl Fn(&UnixStream) -> bool,
    ) -> Vec<(UnixStream, Arc<App>)> {
        let waited: Vec<Waited> = self.waited().collect();
        let (mut came, mut gone, mut connected) = (Vec::new(), Vec::new(), false);
        for spoke in spoke {
            match waited.get(spoke) {
                Some(Waited::Runners) => connected = true,
                Some(&Waited::Line(at)) if !self.runners[at].hear() => gone.push(at),
                Some(&Waited::App(at)) if !self.runners[at].accept(&mut came) => gone.push(at),
                _ => {}
            }
        }
        // From the last place down, so that each place still names the
        // runner it named when it was noted.
        gone.sort_unstable();
        gone.dedup();
        for at in gone.into_iter().rev() {
            self.runners.remove(at);
        }
        if connected {
            self.take_in(may_bring);
        }
        came
    }

    /// Takes in the runners that connected.
    fn take_in(&mut self, may_bring: impl Fn(&UnixStream) -> bool) {
        while let Ok((stream, _)) = self.listener.accept() {
            if !may_bring(&stream) || stream.set_nonblocking(true).is_err() {
                continue;
            }
            if self.runners.len() >= APPS_MAX {
                tell(&stream, &refused("too many apps show windows"));
                continue;
            }
            self.runners.push(Runner {
                stream,
                line: Vec::new(),
                noted: None,
                brought: None,
                serving: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Read;
    use std::os::unix::fs::DirBuilderExt;
    use std::path::PathBuf;
    use std::time::Duration;

    use sysapi::deadline::Deadline;
    use sysapi::poll::{PollFd, poll};

    use super::*;
    use crate::clients::Kind;

    /// A folder of the test's own with the runners' socket in it.
    struct Scratch {
        folder: PathBuf,
        apps: Apps,
    }

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let folder =
                std::env::temp_dir().join(format!("windowd-apps-{name}-{}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&folder).unwrap();
            let listener = UnixListener::bind(folder.join("wayland-0.apps")).unwrap();
            Scratch { apps: Apps::new(listener).unwrap(), folder }
        }

        /// A runner that brings a socket bound at `name` with `line`.
        fn runner(&mut self, name: &str, line: &str) -> (UnixStream, PathBuf) {
            let path = self.folder.join(name);
            let socket = UnixListener::bind(&path).unwrap();
            let runner = UnixStream::connect(self.folder.join("wayland-0.apps")).unwrap();
            net::send_with_fds(&runner, line.as_bytes(), &[socket.as_fd()]).unwrap();
            self.turn();
            (runner, path)
        }

        /// Hears whatever spoke, as windowd's loop does. Returns the
        /// programs that came.
        fn turn(&mut self) -> Vec<(UnixStream, Arc<App>)> {
            let mut came = Vec::new();
            // A runner is taken in by one turn and heard by the next.
            for _ in 0..3 {
                let spoke: Vec<usize> = {
                    let mut fds: Vec<PollFd<'_>> =
                        self.apps.waited_on().map(|fd| PollFd::new(fd, libc::POLLIN)).collect();
                    poll(&mut fds, Some(Duration::from_millis(1))).unwrap();
                    let spoke = fds.iter().enumerate().filter(|(_, fd)| fd.revents() != 0);
                    spoke.map(|(at, _)| at).collect()
                };
                came.extend(self.apps.hear(spoke, |_| true));
            }
            came
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    /// The line `runner` was answered with.
    fn answered(runner: &UnixStream) -> String {
        let mut bytes = [0u8; LINE_MAX];
        let mut runner = Deadline::new(runner, Duration::from_secs(5)).unwrap();
        let read = runner.read(&mut bytes).unwrap();
        String::from_utf8_lossy(&bytes[..read]).into_owned()
    }

    #[test]
    fn a_program_that_comes_through_an_app_s_socket_is_that_app() {
        let mut scratch = Scratch::new("app");
        let (notes, at_notes) = scratch.runner("notes", "app org.example.notes\n");
        let (clips, at_clips) = scratch.runner("clips", "app org.example.clips clipboard.read\n");
        assert_eq!((answered(&notes).as_str(), answered(&clips).as_str()), ("ok\n", "ok\n"));
        let _first = UnixStream::connect(&at_notes).unwrap();
        let _second = UnixStream::connect(&at_clips).unwrap();
        let _third = UnixStream::connect(&at_notes).unwrap();
        let mut came: Vec<(String, bool)> = scratch
            .turn()
            .into_iter()
            .map(|(_, app)| (app.id.clone(), app.reads_clipboard))
            .collect();
        came.sort();
        let (clips, notes) = ("org.example.clips".to_owned(), "org.example.notes".to_owned());
        assert_eq!(came, [(clips, true), (notes.clone(), false), (notes, false)]);
    }

    #[test]
    fn an_app_s_socket_is_listened_at_until_its_runner_ends() {
        let mut scratch = Scratch::new("ends");
        let (runner, at) = scratch.runner("notes", "app org.example.notes\n");
        assert_eq!(answered(&runner), "ok\n");
        drop(runner);
        scratch.turn();
        assert_eq!(scratch.apps.runners.len(), 0);
        // The socket's file is the runner's to take away. Nothing
        // listens at it: windowd's copy was the last.
        assert!(UnixStream::connect(&at).is_err());
    }

    #[test]
    fn a_runner_that_says_anything_but_its_line_is_let_go_of() {
        let mut scratch = Scratch::new("lines");
        let (not_a_line, _) = scratch.runner("a", "display org.example.notes\n");
        assert!(answered(&not_a_line).starts_with("refused a runner says `app ID`"));
        let (too_long, _) = scratch.runner("b", &"x".repeat(LINE_MAX + 1));
        assert_eq!(answered(&too_long), "refused a runner says one line\n");
        let no_socket = UnixStream::connect(scratch.folder.join("wayland-0.apps")).unwrap();
        (&no_socket).write_all(b"app org.example.notes\n").unwrap();
        scratch.turn();
        assert_eq!(answered(&no_socket), "refused no socket came with the line\n");
        assert_eq!(scratch.apps.runners.len(), 0);
        // One that wrote its line and writes again has said too much.
        let (twice, at) = scratch.runner("c", "app org.example.notes\n");
        assert_eq!(answered(&twice), "ok\n");
        (&twice).write_all(b"app org.example.other\n").unwrap();
        scratch.turn();
        assert_eq!(scratch.apps.runners.len(), 0);
        assert!(UnixStream::connect(&at).is_err());
    }

    #[test]
    fn a_runner_is_of_the_app_authd_noted_and_of_no_other() {
        let mut scratch = Scratch::new("noted");
        let noted = |line: &str| format!("noted org.example.notes\n{line}");
        let (its_own, at) = scratch.runner("a", &noted("app org.example.notes clipboard.read\n"));
        assert_eq!(answered(&its_own), "ok\n");
        let _program = UnixStream::connect(&at).unwrap();
        let came = scratch.turn();
        assert_eq!((came[0].1.id.as_str(), came[0].1.reads_clipboard), ("org.example.notes", true));
        // It cannot name another app, nor note another itself.
        let of_another = "refused authd started that runner for another app\n";
        for (name, says, answer) in [
            ("b", "app org.example.mail\n", of_another),
            ("c", "noted org.example.mail\n", "refused a runner says `app ID` and its grants\n"),
        ] {
            let (runner, at) = scratch.runner(name, &noted(says));
            assert_eq!(answered(&runner), answer);
            assert!(UnixStream::connect(&at).is_err());
        }
        // The two lines may come apart, as two programs write them.
        let path = scratch.folder.join("d");
        let socket = UnixListener::bind(&path).unwrap();
        let runner = UnixStream::connect(scratch.folder.join("wayland-0.apps")).unwrap();
        (&runner).write_all(b"noted org.example.no").unwrap();
        scratch.turn();
        (&runner).write_all(b"tes\n").unwrap();
        scratch.turn();
        net::send_with_fds(&runner, b"app org.example.mail\n", &[socket.as_fd()]).unwrap();
        scratch.turn();
        assert_eq!(answered(&runner), of_another);
    }

    #[test]
    fn a_line_may_come_in_pieces_and_what_is_no_socket_ends_its_runner() {
        let mut scratch = Scratch::new("pieces");
        let path = scratch.folder.join("notes");
        let socket = UnixListener::bind(&path).unwrap();
        let runner = UnixStream::connect(scratch.folder.join("wayland-0.apps")).unwrap();
        net::send_with_fds(&runner, b"app org.exam", &[socket.as_fd()]).unwrap();
        scratch.turn();
        (&runner).write_all(b"ple.notes\n").unwrap();
        scratch.turn();
        assert_eq!(answered(&runner), "ok\n");
        let _program = UnixStream::connect(&path).unwrap();
        assert_eq!(scratch.turn().len(), 1);
        // A connection is no socket to listen at: nothing is accepted
        // from it, and its runner goes.
        let (ours, theirs) = UnixStream::pair().unwrap();
        let other = UnixStream::connect(scratch.folder.join("wayland-0.apps")).unwrap();
        net::send_with_fds(&other, b"app org.example.other\n", &[ours.as_fd()]).unwrap();
        scratch.turn();
        assert_eq!((answered(&other).as_str(), scratch.apps.runners.len()), ("ok\n", 2));
        (&theirs).write_all(b"x").unwrap();
        scratch.turn();
        assert_eq!(scratch.apps.runners.len(), 1);
    }

    #[test]
    fn one_runner_more_than_the_most_is_refused() {
        let mut scratch = Scratch::new("most");
        let runners: Vec<UnixStream> = (0..APPS_MAX)
            .map(|at| scratch.runner(&format!("app-{at}"), &format!("app org.example.a{at}\n")).0)
            .collect();
        assert!(runners.iter().all(|runner| answered(runner) == "ok\n"));
        let (one_more, _) = scratch.runner("more", "app org.example.more\n");
        assert_eq!(answered(&one_more), "refused too many apps show windows\n");
        // Its place is free once a runner ends.
        drop(runners);
        scratch.turn();
        let (again, _) = scratch.runner("again", "app org.example.again\n");
        assert_eq!(answered(&again), "ok\n");
    }

    #[test]
    fn a_session_s_apps_come_from_root_alone() {
        let who = |user, kind| Who { user, process: 40, kind };
        let (own, root) = (who(1000, Kind::Own), who(0, Kind::Elevated));
        assert!(!may_bring(&own, true) && may_bring(&root, true));
        assert!(may_bring(&own, false) && may_bring(&root, false));
    }

    #[test]
    fn a_program_that_may_not_bring_a_socket_is_not_heard() {
        let mut scratch = Scratch::new("may");
        let runner = UnixStream::connect(scratch.folder.join("wayland-0.apps")).unwrap();
        let spoke = [0];
        assert!(scratch.apps.hear(spoke, |_| false).is_empty());
        assert_eq!(scratch.apps.runners.len(), 0);
        let mut end = [0u8; 1];
        let mut runner = Deadline::new(&runner, Duration::from_secs(5)).unwrap();
        assert_eq!(runner.read(&mut end).unwrap(), 0);
    }
}
