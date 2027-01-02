// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A process of this program's beside the runner of an app.
//!
//! Some of what an app finds in its view is served by a process that builds
//! views of its own: the web engine's ([`super::web`]) and its children's
//! ([`super::less`]). Building one takes slots that no other thread may open
//! anything in, so it is no thread of the runner's. Such a process is started
//! with its descriptors on a connection that is its standard input, and that
//! connection is all that ties it to the runner: it ends, with what it
//! started, once the connection closes, however the runner ended ([`Beside`]).
//! The app connects to a socket in a folder of the person's alone
//! ([`Socket`]), which the runner attaches in the app's view.
//!
//! When such a process stays after its app has ended, look at who else holds
//! the runner's end of the connection.

use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use sysapi::poll::{self, PollFd};

use super::run;

/// Faults in this time, this many, are followed by a rest as long.
const FAULTS: usize = 3;
const REST: Duration = Duration::from_secs(60);

/// A socket in a folder of the person's alone. Dropping it takes both away.
#[derive(Debug)]
pub struct Socket {
    folder: String,
    name: &'static str,
}

impl Socket {
    /// Makes `folder` for the account `uid`, and listens at `name` in it.
    ///
    /// # Errors
    ///
    /// Which of the two can't be made, and why.
    pub fn listen(
        folder: String,
        name: &'static str,
        uid: u32,
    ) -> Result<(Socket, UnixListener), String> {
        run::own_folder(&folder, uid)?;
        // From here on the folder goes with this, however this ends.
        let socket = Socket { folder, name };
        let path = socket.path();
        // One left by a run that ended without removing it.
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).map_err(|err| format!("{path}: {err}"))?;
        Ok((socket, listener))
    }

    /// The folder, which goes into the app's view.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub fn folder(&self) -> &str {
        &self.folder
    }

    fn path(&self) -> String {
        format!("{}/{}", self.folder, self.name)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.path());
        let _ = std::fs::remove_dir(&self.folder);
    }
}

/// A process that runs until its connection closes, and that connection.
/// Dropping this closes it and waits for the process.
#[derive(Debug)]
pub struct Beside(Option<(UnixStream, Child)>);

impl Beside {
    /// Starts `command` with a connection as its standard input, on which it
    /// finds a byte and `fds`.
    ///
    /// # Errors
    ///
    /// What the start fails with. A process that started ends then.
    pub fn start(mut command: Command, fds: &[BorrowedFd<'_>]) -> io::Result<Beside> {
        let (connection, its) = UnixStream::pair()?;
        let child = command.stdin(OwnedFd::from(its)).stdout(Stdio::null()).spawn()?;
        // The command holds the other end of the connection as well.
        drop(command);
        let mut beside = Beside(None);
        let (connection, _) = beside.0.insert((connection, child));
        sysapi::net::send_with_fds(connection, b"x", fds)?;
        Ok(beside)
    }

    /// The connection, which has something to read once the process is gone.
    pub fn connection(&self) -> Option<BorrowedFd<'_>> {
        self.0.as_ref().map(|(connection, _)| connection.as_fd())
    }

    /// The process's number, which no other has later.
    pub fn number(&self) -> Option<u32> {
        self.0.as_ref().map(|(_, child)| child.id())
    }

    /// Has the process end, if it has not, and gives how it did.
    ///
    /// # Errors
    ///
    /// When it cannot be waited for.
    pub fn end(mut self) -> io::Result<ExitStatus> {
        let (connection, mut child) = self.0.take().ok_or(ErrorKind::NotFound)?;
        drop(connection);
        child.wait()
    }
}

impl Drop for Beside {
    fn drop(&mut self) {
        if let Some((connection, mut child)) = self.0.take() {
            drop(connection);
            let _ = child.wait();
        }
    }
}

/// Waits until `fd` has something to read or has closed, or `until` has
/// come. Returns whether it was `fd`. `word` is the subcommand that waits.
pub fn wait_for(word: &str, fd: BorrowedFd<'_>, until: Option<Instant>) -> bool {
    loop {
        match poll::poll_until(&mut [PollFd::new(fd, libc::POLLIN)], until) {
            Ok(ready) => return ready > 0,
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            // Nothing can be waited for, so nothing is served.
            Err(err) => {
                eprintln!("bundle: {word}: {err}");
                std::process::exit(1);
            }
        }
    }
}

/// Closes each connection that waits at `listener`, so that the app hears
/// that nobody serves it and does not wait for anyone.
pub fn turn_away(listener: &UnixListener) {
    while poll::wait_readable(listener, Duration::ZERO).unwrap_or(false) {
        if listener.accept().is_err() {
            return;
        }
    }
}

/// When the last ones ended by a fault.
#[derive(Debug, Default)]
pub struct Faults(VecDeque<Instant>);

impl Faults {
    /// Counts one at `now`. Returns until when none is started, if there were
    /// too many.
    pub fn rest(&mut self, now: Instant) -> Option<Instant> {
        self.0.push_back(now);
        self.0.retain(|fault| now.duration_since(*fault) < REST);
        if self.0.len() < FAULTS {
            return None;
        }
        self.0.clear();
        Some(now + REST)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn three_faults_in_a_minute_are_followed_by_a_rest() {
        let (mut faults, start) = (Faults::default(), Instant::now());
        let at = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(faults.rest(at(0)), None);
        assert_eq!(faults.rest(at(50)), None);
        // The first is more than a minute ago.
        assert_eq!(faults.rest(at(61)), None);
        assert_eq!(faults.rest(at(62)), Some(at(122)));
        assert_eq!(faults.rest(at(123)), None, "they count anew after it");
    }

    #[test]
    fn who_waits_at_the_socket_hears_that_nobody_serves_it() {
        let path = std::env::temp_dir().join(format!("bundle-beside-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let mut waits = [(); 2].map(|()| UnixStream::connect(&path).unwrap());
        assert!(wait_for("test", listener.as_fd(), None));
        turn_away(&listener);
        for stream in &mut waits {
            assert_eq!(stream.read(&mut [0; 1]).unwrap(), 0);
        }
        assert!(!wait_for("test", listener.as_fd(), Some(Instant::now())));
        std::fs::remove_file(&path).unwrap();
    }
}
