// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's way to children with less, as its runner has it.
//!
//! The socket is there before the app. Nobody is behind it but a thread of the
//! runner's, which starts `bundle run-less` at the first connection and hands
//! it the socket, and starts it again at the next one if it ended by a fault.
//! When the app has ended, so does `run-less`, and with it every child; and as
//! soon as bundled has the app end ([`End`]), which the app may take its time
//! over. What `run-less` leaves running, as when somebody kills it together
//! with what ends the children after it, the thread kills.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixListener;
use std::process::{Command, ExitStatus};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sysapi::less::SOCKET;
use sysapi::poll::{self, PollFd};

use super::WORD;
use crate::bundles::beside::{Beside, Faults, Socket, turn_away};
use crate::bundles::confine::PROGRAM;
use crate::bundles::run::Given;
use crate::proc::{self, Process};

/// How long what is left of the children is killed for, and how often it is
/// looked at whether any is.
const KILL_TIME: Duration = Duration::from_secs(5);
const LOOK: Duration = Duration::from_millis(20);

/// An app's way to its children for one run. Dropping it ends them and takes
/// the socket away.
pub(crate) struct Offered {
    socket: Socket,
    /// What waits at it: none yet, or the thread, if it could be started.
    waits: Mutex<Waits>,
    end: End,
}

enum Waits {
    Ready(Box<Ready>),
    Served(Option<JoinHandle<()>>),
}

/// Ends an app's children, and what starts them, before the app has ended.
/// No other is started then, also when this comes before [`Offered::open`].
#[derive(Clone)]
pub(crate) struct End(Arc<(Mutex<Goes>, Condvar)>);

struct Goes {
    /// The end of a pipe that the thread waits for to close.
    on: Option<OwnedFd>,
    /// Whether the thread or any of them may still run.
    runs: bool,
}

impl End {
    fn new(on: OwnedFd) -> End {
        End(Arc::new((Mutex::new(Goes { on: Some(on), runs: false }), Condvar::new())))
    }

    fn goes(&self) -> MutexGuard<'_, Goes> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has them end, and waits for nothing.
    pub(crate) fn now(&self) {
        drop(self.goes().on.take());
    }

    /// Waits for as long as `time` until none of them runs, after
    /// [`End::now`], and says whether that is so.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn is_over_within(&self, time: Duration) -> bool {
        let waited = self.0.1.wait_timeout_while(self.goes(), time, |goes| goes.runs);
        !waited.unwrap_or_else(PoisonError::into_inner).0.runs
    }
}

/// The thread, as [`End`] knows of it: over once this is gone, also by a
/// fault.
struct Runs(Option<End>);

impl Runs {
    fn of(end: &End) -> Runs {
        end.goes().runs = true;
        Runs(Some(end.clone()))
    }

    /// Some of the children run on after the thread.
    fn stay(mut self) {
        self.0 = None;
    }
}

impl Drop for Runs {
    fn drop(&mut self) {
        if let Some(End(end)) = self.0.take() {
            end.0.lock().unwrap_or_else(PoisonError::into_inner).runs = false;
            end.1.notify_all();
        }
    }
}

/// What the thread has.
struct Ready {
    app: String,
    outbound: bool,
    local: bool,
    listener: UnixListener,
    /// Closed once the children are to end.
    ended: OwnedFd,
}

impl Offered {
    /// The folder that the sandbox sees at [`sysapi::less::FOLDER`].
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn folder(&self) -> &str {
        self.socket.folder()
    }

    /// Starts to wait for the app, once the runner opens nothing more of its
    /// own: what this starts could land in a slot that the runner has in use.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn open(&self) {
        let mut waits = self.waits.lock().unwrap_or_else(PoisonError::into_inner);
        let served = Waits::Served(None);
        let Waits::Ready(ready) = std::mem::replace(&mut *waits, served) else { return };
        let app = ready.app.clone();
        let named = std::thread::Builder::new().name("less".into());
        let runs = Runs::of(&self.end);
        let waits_there = move || {
            if !ready.wait() {
                runs.stay();
            }
        };
        match named.spawn(waits_there) {
            Ok(thread) => *waits = Waits::Served(Some(thread)),
            Err(err) => eprintln!("bundle: {app}: no child with less: {err}"),
        }
    }

    /// What ends them for whoever has the app end.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn end(&self) -> End {
        self.end.clone()
    }
}

impl Drop for Offered {
    fn drop(&mut self) {
        self.end.now();
        let waits = self.waits.get_mut().unwrap_or_else(PoisonError::into_inner);
        if let Waits::Served(thread) = waits {
            // One that panicked has said so.
            let _ = thread.take().map(JoinHandle::join);
        }
    }
}

/// Has the app `app`, which has the network in `given`, reach what starts its
/// children, in a folder beside its `/tmp` at `tmp`.
///
/// # Errors
///
/// When the socket, or the pipe by which they end, cannot be made, in words.
pub(crate) fn offer(app: &str, given: &Given, tmp: &str, uid: u32) -> Result<Offered, String> {
    let folder = format!("{tmp}.less-{}", std::process::id());
    let (socket, listener) = Socket::listen(folder, SOCKET, uid)?;
    // Whoever takes a connection looks first, and the app may have hung up.
    listener.set_nonblocking(true).map_err(|err| format!("its socket: {err}"))?;
    let (ended, end) = sysapi::fd::pipe().map_err(|err| format!("what ends them: {err}"))?;
    let (app, outbound, local) = (app.into(), given.outbound, given.local);
    let ready = Ready { app, outbound, local, listener, ended };
    let end = End::new(end);
    Ok(Offered { socket, waits: Mutex::new(Waits::Ready(Box::new(ready))), end })
}

/// What was waited for.
#[derive(Debug, PartialEq, Eq)]
enum Came {
    /// The app's end.
    End,
    /// Something at the other descriptor, or its end.
    Other,
    /// The moment.
    Time,
}

/// Waits for the first of these.
fn wait(ended: BorrowedFd<'_>, other: Option<BorrowedFd<'_>>, until: Option<Instant>) -> Came {
    loop {
        let mut waited = [PollFd::new(ended, libc::POLLIN), PollFd::optional(other, libc::POLLIN)];
        match poll::poll_until(&mut waited, until) {
            Ok(0) => return Came::Time,
            Ok(_) if waited[0].revents() != 0 => return Came::End,
            Ok(_) => return Came::Other,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            // Nothing can be waited for, so nothing is served.
            Err(err) => {
                eprintln!("bundle: {WORD}: {err}");
                return Came::End;
            }
        }
    }
}

impl Ready {
    /// Starts what starts the children whenever the app asks and nobody is
    /// there, until the app has ended. Whether none of them runs on.
    fn wait(&self) -> bool {
        let (ended, mut faults) = (self.ended.as_fd(), Faults::default());
        let mut none_left = true;
        loop {
            if wait(ended, Some(self.listener.as_fd()), None) == Came::End {
                return none_left;
            }
            let why = match self.start() {
                Ok(beside) => {
                    let over = wait(ended, beside.connection(), None) == Came::End;
                    let (number, status) = (beside.number(), beside.end());
                    if let Some(number) = number
                        && !status.as_ref().is_ok_and(ExitStatus::success)
                        && !kill_all(|| left(number, &proc::processes().unwrap_or_default()), LOOK)
                    {
                        eprintln!("bundle: {}: some of its children run on", self.app);
                        none_left = false;
                    }
                    if over {
                        return none_left;
                    }
                    status.map_or_else(|err| err.to_string(), |status| status.to_string())
                }
                Err(err) => err.to_string(),
            };
            eprintln!("bundle: {}: what starts its children ended: {why}", self.app);
            // What still waits at the socket would start the next one at once.
            turn_away(&self.listener);
            let Some(rest) = faults.rest(Instant::now()) else { continue };
            loop {
                match wait(ended, Some(self.listener.as_fd()), Some(rest)) {
                    Came::End => return none_left,
                    Came::Other => turn_away(&self.listener),
                    Came::Time => break,
                }
            }
        }
    }

    fn start(&self) -> io::Result<Beside> {
        let mut command = Command::new(PROGRAM);
        command.args([WORD, &self.app]);
        command.args(self.outbound.then_some("--outbound"));
        command.args(self.local.then_some("--local"));
        Beside::start(command, &[self.listener.as_fd()])
    }
}

/// The numbers of those of `all` that run in the domain of the children which
/// process `number` started.
fn left(number: u32, all: &[Process]) -> Vec<u64> {
    let domain = format!("less-{number}");
    let of_it = all.iter().filter(|process| process.domain_path.split('/').any(|at| at == domain));
    of_it.filter(|process| process.state != "exited").map(|process| process.number).collect()
}

/// Kills what `left` lists until it lists nothing, and looks again after
/// `pause`: whether nothing is left after [`KILL_TIME`].
fn kill_all(left: impl Fn() -> Vec<u64>, pause: Duration) -> bool {
    let until = Instant::now() + KILL_TIME;
    loop {
        let left = left();
        if left.is_empty() {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        for process in left.into_iter().filter_map(|number| number.try_into().ok()) {
            // One that has ended meanwhile is none to kill.
            let _ = sysapi::process::kill(process, libc::SIGKILL);
        }
        std::thread::sleep(pause);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{ErrorKind, Read as _};
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::ExitStatusExt as _;
    use std::sync::atomic::{AtomicU32, Ordering};

    use sysapi::deadline::Deadline;

    use super::*;

    fn offered(name: &str) -> (Offered, String) {
        let tmp = std::env::temp_dir().join(format!("less-offer-{name}"));
        let uid = sysapi::process::uid();
        let offered = offer("org.example.code", &Given::default(), tmp.to_str().unwrap(), uid);
        let offered = offered.unwrap();
        let path = format!("{}/{SOCKET}", offered.folder());
        (offered, path)
    }

    /// Waits until nobody takes a connection at `path` any more.
    fn is_left(path: &str) {
        let end = Instant::now() + Duration::from_secs(20);
        while UnixStream::connect(path).map_err(|err| err.kind()).err()
            != Some(ErrorKind::ConnectionRefused)
        {
            assert!(Instant::now() < end, "somebody still waits at it");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn no_child_is_started_once_they_are_to_end() {
        let (offered, path) = offered("ended");
        offered.open();
        let end = offered.end();
        assert!(!end.is_over_within(Duration::ZERO), "one could still be started");
        end.now();
        assert!(end.is_over_within(Duration::from_secs(20)));
        is_left(&path);
        end.now();
        drop(offered);
        assert!(!std::path::Path::new(&path).exists());
    }

    #[test]
    fn who_waits_for_their_end_is_not_told_so_while_one_runs_on() {
        let (_ended, on) = sysapi::fd::pipe().unwrap();
        let end = End::new(on);
        assert!(end.is_over_within(Duration::ZERO), "there is no thread yet");
        let runs = Runs::of(&end);
        assert!(!end.is_over_within(Duration::from_millis(1)));
        drop(runs);
        assert!(end.is_over_within(Duration::ZERO));
        Runs::of(&end).stay();
        assert!(!end.is_over_within(Duration::from_millis(1)));
    }

    #[test]
    fn no_child_is_started_when_they_were_to_end_before_the_first_could_be() {
        let (offered, path) = offered("early");
        let waits = UnixStream::connect(&path).unwrap();
        offered.end().now();
        offered.open();
        is_left(&path);
        // It was not taken, so its end is that of the socket.
        let read = Deadline::new(&waits, Duration::from_secs(20)).unwrap().read(&mut [0]);
        assert!(!matches!(&read, Ok(1..)), "{read:?}");
        assert!(read.err().is_none_or(|err| err.kind() != ErrorKind::TimedOut));
    }

    /// What starts the children, killed with what ends them after it, leaves
    /// none of them running.
    #[test]
    fn what_is_left_of_the_children_is_killed_until_nothing_is() {
        let in_domain = |number, domain_path: &str, state: &str| Process {
            number,
            domain_path: domain_path.into(),
            state: state.into(),
            ..Process::default()
        };
        let all = [
            in_domain(1, "people/ana/less-40/1", "running"),
            in_domain(2, "people/ana/less-40", "running"),
            in_domain(3, "people/ana/less-40/2", "exited"),
            in_domain(4, "people/ana/less-401/1", "running"),
            in_domain(5, "people/ana/app-40", "running"),
            in_domain(6, "people/ana", "running"),
        ];
        assert_eq!(left(40, &all), [1, 2]);

        // One that starts another before it ends leaves that one.
        let sleeps = || Command::new("sleep").arg("20").spawn().unwrap();
        let mut children = [sleeps(), sleeps()];
        let looks = AtomicU32::new(0);
        let listed = || match looks.fetch_add(1, Ordering::Relaxed) {
            0 => vec![children[0].id().into()],
            1 => vec![children[1].id().into()],
            _ => Vec::new(),
        };
        assert!(kill_all(listed, Duration::from_millis(1)));
        for child in &mut children {
            assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGKILL));
        }
    }

    #[test]
    fn an_app_that_was_never_waited_for_leaves_nothing_behind() {
        let (offered, path) = offered("never");
        drop(offered);
        assert!(!std::path::Path::new(&path).exists());
    }
}
