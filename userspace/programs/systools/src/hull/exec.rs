// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull exec`'s side of a process the keeper starts in a container (ADR
//! 0635): the descriptors it sends with the request, and the wait for the
//! process, as runc's `exec` waits.
//!
//! The keeper makes the process in the container's domain, so the keeper
//! is its parent and the one that can wait for it; it tells `hull exec`
//! the process's end on the connection the request came on. Without
//! `--detach`, `hull exec` waits on it, passes the signals it gets on to
//! the process, and exits with its status, copying between its own
//! terminal and the process's when the process has one. With `--detach`,
//! a stand-in forked from `hull exec` waits in its place: it is what
//! `--pid-file` names, a process of the caller's tree that ends with the
//! process's status and passes signals on, so that hull-monitor, which
//! reaps the pid file's process as conmon does, sees the exec end. The
//! keeper kills a process whose waiter goes first.
//!
//! A caller that wants a shell on a terminal to end when the terminal goes,
//! as containers(1) and devbox(1) do, marks the process with [`HANGS_UP`],
//! which `hull exec` takes out of its environment. hull-monitor reads the
//! mark too and sends the stand-in SIGHUP once its last client has gone,
//! and for a marked process the keeper is then asked to hang its session up
//! ([`Session::hang_up`]). The keeper also does so as a marked process ends,
//! so that nothing it left in the background goes on.
//!
//! When an exec hangs or ends oddly, `keeper.log` in the state folder
//! says what the keeper started and when its caller left.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::time::Duration;

use sysapi::Pid;
use sysapi::fd::{self, Standard};
use sysapi::poll::{self, PollFd};
use sysapi::process::{self, Fork};
use sysapi::terminal::{self, When};

use super::commands::{NULL, PASSED_ON, exit_code};
use super::keeper::Session;
use crate::util::{Fail, fail};

/// The variable that marks a process of `exec` as one that ends when its
/// terminal goes, as Podman's `--env` takes it. conmon's exec sessions have
/// no such end, so it is Hull's own, for hull and hull-monitor to read.
pub const HANGS_UP: &str = "HULL_EXEC_HANGS_UP=1";

/// Whether a process with the environment `env` has the mark [`HANGS_UP`].
pub fn hangs_up(env: &[String]) -> bool {
    env.iter().any(|variable| variable == HANGS_UP)
}

/// Takes [`HANGS_UP`] out of `env`, whatever its value: whether it was set.
pub fn take_mark(env: &mut Vec<String>) -> bool {
    let marked = hangs_up(env);
    let name = |variable: &str| variable.split('=').next().map(str::to_owned);
    env.retain(|variable| name(variable) != name(HANGS_UP));
    marked
}

/// How long the last of a terminal's output may take to come once the
/// process has ended.
const DRAIN: Duration = Duration::from_millis(100);

/// The descriptors `--preserve-fds` names, 3 and up, that are open and
/// were left to this process, with the number each is: claimed first, so
/// that nothing opened here takes a number among them.
pub fn preserved(count: u32) -> Vec<(u32, OwnedFd)> {
    (3..3 + count).filter_map(|n| Some((n, fd::handed_down(n.cast_signed()).ok()?))).collect()
}

/// The process's descriptors and the number each takes in it: the
/// terminal as 0, 1 and 2, or this process's own, then `preserved`.
pub fn descriptors<'a>(
    terminal: Option<&'a OwnedFd>,
    preserved: &'a [(u32, OwnedFd)],
) -> (Vec<BorrowedFd<'a>>, Vec<u32>) {
    let standard = [Standard::Input, Standard::Output, Standard::Error];
    let mut fds: Vec<BorrowedFd<'a>> = match terminal {
        Some(terminal) => vec![terminal.as_fd(); 3],
        None => standard.map(Standard::fd).to_vec(),
    };
    let mut numbers = vec![0, 1, 2];
    for (n, fd) in preserved {
        fds.push(fd.as_fd());
        numbers.push(*n);
    }
    (fds, numbers)
}

/// Passes the signals of [`PASSED_ON`], which the caller has blocked, on
/// to process `pid`, from a thread that takes them for good. With
/// `resize`, the leader of the process's terminal, SIGWINCH gives that
/// terminal the size of this one's instead, which signals the process.
/// With `marked`, the session of a process that had [`HANGS_UP`], SIGHUP
/// has the keeper hang up every process of it.
pub fn pass_on(pid: Pid, resize: Option<OwnedFd>, marked: Option<Session>) {
    // A process whose signals cannot be passed on still runs and ends; the
    // wait does not depend on the thread.
    let _ = std::thread::Builder::new().name("signals".into()).spawn(move || {
        while let Ok(signal) = sysapi::signal::wait(&PASSED_ON) {
            match (signal, &resize, &marked) {
                (libc::SIGWINCH, Some(leader), _) => {
                    if let Ok(size) = terminal::window_size(io::stdin()) {
                        let _ = terminal::set_window_size(leader, size);
                    }
                }
                (libc::SIGHUP, _, Some(session)) => {
                    // A keeper that has gone took the process with it.
                    let _ = session.hang_up();
                }
                _ => {
                    let _ = process::kill(pid, signal);
                }
            }
        }
    });
}

/// The process's machine number, as signals take it.
fn pid_of(session: &Session) -> Result<Pid, Fail> {
    Pid::try_from(session.machine).map_err(|_| fail(format!("process {}", session.machine)))
}

/// Waits for `session`'s process, passing signals on: its status as a
/// shell gives it.
///
/// # Errors
///
/// When the keeper ended without saying how the process did.
pub fn wait_for(session: &Session) -> Result<i32, Fail> {
    pass_on(pid_of(session)?, None, session.marked());
    status_of(session)
}

fn status_of(session: &Session) -> Result<i32, Fail> {
    let status = session.wait().map_err(|error| fail(format!("waiting: {error}")))?;
    Ok(exit_code(ExitStatus::from_raw(status)))
}

/// Forks the stand-in that waits for `session`'s process in this one's
/// place, as [`wait_for`] does, and ends with its status: its number, for
/// the pid file. The stand-in's 0, 1 and 2 are the null device, so that
/// the process's streams end when the process does. It leads a process
/// group, as a process runc starts does: Podman sends the signals that
/// `podman exec` gets, the terminal's hang-up among them, to the group of
/// the pid file's number, and takes a group that is not there for a process
/// that has ended.
///
/// # Errors
///
/// When no process can be forked.
pub fn stand_in(session: &Session) -> Result<Pid, Fail> {
    match process::fork().map_err(|error| fail(format!("a process to wait for it: {error}")))? {
        Fork::Parent(pid) => {
            // From here, so that the group is there before the pid file is.
            // It fails only for a stand-in that has ended with its process.
            let _ = process::set_process_group(pid, pid);
            Ok(pid)
        }
        Fork::Child => {
            if let Ok(null) = OpenOptions::new().read(true).write(true).open(NULL) {
                for which in [Standard::Input, Standard::Output, Standard::Error] {
                    let _ = fd::redirect(which, &null);
                }
            }
            // A keeper that ended without a word leaves no status to give.
            let code = wait_for(session).unwrap_or(1);
            process::exit_now(code)
        }
    }
}

/// The terminal's settings from before it was made raw, put back when
/// this is dropped.
struct Raw(Option<terminal::Attributes>);

impl Raw {
    /// Makes this process's terminal raw, if its input is one, so that
    /// each key reaches the process's terminal as it is typed.
    fn set() -> Raw {
        let Ok(saved) = terminal::attributes(io::stdin()) else { return Raw(None) };
        let mut raw = saved;
        terminal::make_raw(&mut raw);
        let _ = terminal::set_attributes(io::stdin(), When::Now, &raw);
        Raw(Some(saved))
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        if let Some(saved) = &self.0 {
            let _ = terminal::set_attributes(io::stdin(), When::Drained, saved);
        }
    }
}

/// Waits for `session`'s process, whose terminal's leader is `leader`,
/// as runc's `exec --tty` does without a console socket: what this
/// process reads goes to the process's terminal, what the process writes
/// comes to this one's output, and its size follows this one's. Its
/// status as a shell gives it.
///
/// # Errors
///
/// When the keeper ended without saying how the process did, or the
/// wait fails.
pub fn relay(session: &Session, leader: &OwnedFd) -> Result<i32, Fail> {
    let _raw = Raw::set();
    pass_on(pid_of(session)?, leader.try_clone().ok(), session.marked());
    let stdin = io::stdin();
    let (mut reading, mut writing) = (true, true);
    let mut buffer = [0u8; 4096];
    loop {
        let mut fds = [
            PollFd::optional(writing.then(|| leader.as_fd()), libc::POLLIN),
            PollFd::optional(reading.then(|| stdin.as_fd()), libc::POLLIN),
            PollFd::new(session.as_fd(), libc::POLLIN),
        ];
        match poll::poll(&mut fds, None) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(fail(format!("the terminal: {error}"))),
        }
        let [from_process, from_person, ended] = fds.map(|fd| fd.revents() != 0);
        if from_process {
            writing = copy_out(leader, &mut buffer);
        }
        if from_person {
            match fd::read(&stdin, &mut buffer) {
                Ok(read) if read > 0 => write_all(leader, &buffer[..read]),
                _ => reading = false,
            }
        }
        if ended {
            break;
        }
    }
    // The process's last output can come after the keeper's word.
    while writing && poll::wait_readable(leader, DRAIN).unwrap_or(false) {
        writing = copy_out(leader, &mut buffer);
    }
    status_of(session)
}

/// Copies what the process's terminal has to this process's output:
/// whether the terminal is still open.
fn copy_out(leader: &OwnedFd, buffer: &mut [u8]) -> bool {
    match fd::read(leader, buffer) {
        Ok(read) if read > 0 => {
            let mut stdout = io::stdout().lock();
            // An output that is gone loses what the process writes, and
            // the process still runs to its end.
            let _ = stdout.write_all(&buffer[..read]).and_then(|()| stdout.flush());
            true
        }
        // The terminal's last holder closed it.
        _ => false,
    }
}

/// Writes all of `bytes` to `to`, as far as it takes them.
fn write_all(to: impl AsFd, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        match fd::write(&to, bytes) {
            Ok(0) => return,
            Ok(written) => bytes = &bytes[written..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsRawFd;

    use super::*;

    #[test]
    fn the_mark_is_taken_out_of_the_environment_whatever_its_value() {
        let env = |words: &[&str]| words.iter().map(ToString::to_string).collect::<Vec<_>>();
        let mut marked = env(&["PATH=/bin", HANGS_UP, "HULL_EXEC_HANGS_UPS=1"]);
        assert!(hangs_up(&marked) && take_mark(&mut marked));
        assert_eq!(marked, env(&["PATH=/bin", "HULL_EXEC_HANGS_UPS=1"]));
        let mut off = env(&["HULL_EXEC_HANGS_UP=0", "TERM=linux"]);
        assert!(!take_mark(&mut off));
        assert_eq!(off, env(&["TERM=linux"]));
    }

    #[test]
    fn the_process_has_the_terminal_or_these_streams_then_the_preserved_ones() {
        let (read, write) = fd::pipe().unwrap();
        let preserved = [(3, read), (5, write)];
        let (fds, numbers) = descriptors(None, &preserved);
        assert_eq!(numbers, [0, 1, 2, 3, 5]);
        let raw: Vec<i32> = fds.iter().map(AsRawFd::as_raw_fd).collect();
        assert_eq!(raw[..3], [0, 1, 2]);
        assert_eq!(raw[3..], [preserved[0].1.as_raw_fd(), preserved[1].1.as_raw_fd()]);
        let (terminal, _) = fd::pipe().unwrap();
        let (fds, numbers) = descriptors(Some(&terminal), &[]);
        assert_eq!(numbers, [0, 1, 2]);
        assert!(fds.iter().all(|fd| fd.as_raw_fd() == terminal.as_raw_fd()));
    }
}
