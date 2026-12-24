// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! findd(8), which finds the person's files and keeps their index. docd
//! starts it, a while after its own start or as soon as a program looks for
//! something, and gives it the socket that they do it by.
//!
//! docd has the socket too, so a findd that ended is started again. Until
//! then whoever connects is let go at once, and looks through the folders
//! itself.

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

use sysapi::net;
use sysapi::poll::{PollFd, poll_until};

use crate::report::report;

/// The program.
const FINDD: &str = "/system/commands/findd";

/// How long after docd's own start it is started without a question: a
/// sign-in has better things to do at first than to look at every folder.
const STARTS_AFTER: Duration = Duration::from_mins(2);

/// One that ended sooner than this after its start did nothing.
const SOON: Duration = Duration::from_secs(10);

/// The longest rest after such an end: the first is a second, and each next
/// one in a row twice as long.
const REST_MOST: Duration = Duration::from_mins(5);

/// Starts findd(8): its standard input is the connection by which it gets
/// its socket, and at whose end it ends.
///
/// # Errors
///
/// What starting it fails with.
pub fn findd(link: UnixStream) -> io::Result<Child> {
    Command::new(FINDD).stdin(OwnedFd::from(link)).spawn()
}

/// Starts a process that finds files, with this as its standard input.
pub type Starts = fn(UnixStream) -> io::Result<Child>;

/// What was waited for.
enum Came {
    /// A program that looks for something.
    Program,
    /// The time.
    Time,
    /// The end of it all.
    End,
}

/// Has findd serve `listener` until `until` closes. `starts` starts one.
///
/// # Errors
///
/// What waiting fails with.
pub fn keep(listener: &UnixListener, until: &UnixStream, starts: Starts) -> io::Result<()> {
    if let Came::End = wait(listener, until, Instant::now() + STARTS_AFTER)? {
        return Ok(());
    }
    let mut short = 0;
    loop {
        let started = Instant::now();
        match run(listener, until, starts) {
            Ok(None) => return Ok(()),
            Ok(Some(ended)) => report(&format!("findd ended: {ended}")),
            Err(why) => report(&format!("{FINDD}: {why}")),
        }
        short = if started.elapsed() < SOON { short + 1 } else { 1 };
        let rest = Duration::from_secs(1 << (short - 1).min(16)).min(REST_MOST);
        let rests_until = Instant::now() + rest;
        loop {
            match wait(listener, until, rests_until)? {
                Came::End => return Ok(()),
                Came::Time => break,
                Came::Program => drop(listener.accept()),
            }
        }
    }
}

/// Waits for a program that connects to `listener`, for the end of `until`,
/// or for the time `at`.
fn wait(listener: &UnixListener, until: &UnixStream, at: Instant) -> io::Result<Came> {
    let mut fds =
        [PollFd::new(until.as_fd(), libc::POLLIN), PollFd::new(listener.as_fd(), libc::POLLIN)];
    polled(&mut fds, Some(at))?;
    Ok(match fds.each_ref().map(|fd| fd.revents() != 0) {
        [true, _] => Came::End,
        [_, true] => Came::Program,
        _ => Came::Time,
    })
}

/// Waits for one of `fds`, or until `at`.
fn polled(fds: &mut [PollFd<'_>], at: Option<Instant>) -> io::Result<()> {
    loop {
        match poll_until(fds, at) {
            Err(why) if why.kind() == io::ErrorKind::Interrupted => {}
            polled => return polled.map(drop),
        }
    }
}

/// Runs one findd to its end, and says how it ended; nothing when it was
/// `until` that did.
fn run(
    listener: &UnixListener,
    until: &UnixStream,
    starts: Starts,
) -> io::Result<Option<ExitStatus>> {
    let (link, its) = UnixStream::pair()?;
    let mut child = starts(its)?;
    let sent = net::send_with_fds(&link, &[0], &[listener.as_fd()]);
    let mut fds =
        [PollFd::new(until.as_fd(), libc::POLLIN), PollFd::new(link.as_fd(), libc::POLLIN)];
    let waited = sent.and_then(|()| polled(&mut fds, None));
    let is_over = fds[0].revents() != 0;
    // It ends at this, if it runs.
    drop(link);
    let ended = child.wait()?;
    waited?;
    Ok(if is_over { None } else { Some(ended) })
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::path::PathBuf;
    use std::thread::{JoinHandle, spawn};

    use super::*;

    /// A socket that is served by what `starts` starts, and its path.
    fn kept(name: &str, starts: Starts) -> (PathBuf, UnixStream, JoinHandle<()>) {
        let path = std::env::temp_dir().join(format!("docd-find-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let (here, until) = UnixStream::pair().unwrap();
        (path, here, spawn(move || keep(&listener, &until, starts).unwrap()))
    }

    #[test]
    fn a_program_that_looks_for_something_starts_it_and_the_end_ends_it() {
        // It reads its link until that ends, as findd does.
        let (path, here, keeps) =
            kept("ends", |link| Command::new("cat").stdin(OwnedFd::from(link)).spawn());
        let _program = UnixStream::connect(&path).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(!keeps.is_finished());
        drop(here);
        keeps.join().unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn while_none_runs_nobody_waits() {
        let (path, here, keeps) = kept("fails", |_| Err(io::ErrorKind::NotFound.into()));
        for _ in 0..3 {
            let mut program = UnixStream::connect(&path).unwrap();
            assert_eq!(program.read(&mut [0]).unwrap(), 0);
        }
        drop(here);
        keeps.join().unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
