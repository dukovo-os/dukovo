// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The relay: a socket apps connect to, and two threads for each app, one
//! for each direction, each a blocking read and a blocking send, so that
//! nothing waits for a poll and neither direction holds up the other.
//!
//! What a read gave is sent on at once and as it was, with the descriptors
//! that came with it. It is parsed first, under a lock the app's two
//! directions share: an app may give an object's number to another as soon
//! as it has read the server's `wl_display.delete_id`, so the server's words
//! must be read before the app's answer to them can be.

use std::ffi::OsString;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::Duration;

use sysapi::net::{FDS_MAX, receive_with_fds, send_with_fds};
use sysapi::poll::{PollFd, poll, wait_readable};
use sysapi::time::monotonic_ns;

use crate::wire::{Broken, Parser, Side};
use crate::{Passed, What};

/// The bytes one read takes, many times what libwayland sends at once.
const READ: usize = 64 * 1024;

/// What passed is kept in a list that has this much room from the start.
const KEPT: usize = 4096;

#[derive(Debug)]
struct Log {
    passed: Vec<Passed>,
    /// The apps that came and have not gone.
    here: usize,
}

/// What every thread of a relay writes to.
#[derive(Debug)]
struct Shared {
    log: Mutex<Log>,
    gone: Condvar,
    surfaces: AtomicU32,
}

/// One app's connection.
#[derive(Debug)]
struct Link {
    number: u32,
    app: UnixStream,
    server: UnixStream,
    parser: Mutex<Parser>,
    gone: AtomicBool,
}

impl Link {
    /// Ends both directions.
    fn shut(&self) {
        // A socket whose other end has closed may refuse; it is ended as it
        // is.
        let _ = self.app.shutdown(std::net::Shutdown::Both);
        let _ = self.server.shutdown(std::net::Shutdown::Both);
    }
}

/// The threads of one app, with what ends them.
#[derive(Debug)]
struct Threads {
    link: Weak<Link>,
    both: [JoinHandle<()>; 2],
}

/// The window server's socket as libwayland finds it, from the values of
/// `WAYLAND_DISPLAY` and `XDG_RUNTIME_DIR`.
///
/// # Errors
///
/// When the values name none.
pub fn server_socket(
    display: Option<OsString>,
    runtime: Option<OsString>,
) -> Result<PathBuf, String> {
    let display = PathBuf::from(display.unwrap_or_else(|| "wayland-0".into()));
    if display.is_absolute() {
        return Ok(display);
    }
    let runtime = runtime.ok_or("XDG_RUNTIME_DIR is not set")?;
    Ok(Path::new(&runtime).join(display))
}

/// A relay between apps and their window server.
#[derive(Debug)]
pub struct Relay {
    socket: PathBuf,
    shared: Arc<Shared>,
    /// Closing it ends the thread that accepts.
    stop: Option<OwnedFd>,
    accepting: Option<JoinHandle<Vec<Threads>>>,
}

impl Relay {
    /// Listens at `socket`, and joins each app that connects there with the
    /// window server at `server`.
    ///
    /// # Errors
    ///
    /// When `socket` cannot be listened at, as when something is there, or a
    /// thread or a pipe cannot be made.
    pub fn start(socket: &Path, server: &Path) -> io::Result<Relay> {
        let listener = UnixListener::bind(socket)?;
        let shared = Arc::new(Shared {
            log: Mutex::new(Log { passed: Vec::with_capacity(KEPT), here: 0 }),
            gone: Condvar::new(),
            surfaces: AtomicU32::new(0),
        });
        let (stopped, stop) = sysapi::fd::pipe()?;
        let (kept, server) = (Arc::clone(&shared), server.to_owned());
        let accepting = std::thread::Builder::new()
            .name("relay".into())
            .spawn(move || accept(&listener, &server, &stopped, &kept))?;
        Ok(Relay {
            socket: socket.to_owned(),
            shared,
            stop: Some(stop),
            accepting: Some(accepting),
        })
    }

    /// What passed since the last call, oldest first.
    pub fn take(&self) -> Vec<Passed> {
        let mut passed =
            std::mem::replace(&mut lock(&self.shared.log).passed, Vec::with_capacity(KEPT));
        // A read of one app is noted after a later one of another that took
        // the lock first.
        passed.sort_by_key(|passed| passed.at_ns);
        passed
    }

    /// Waits until every app that came has gone, so that [`Relay::take`]
    /// gives all they sent, for at most `limit`. Says whether they have.
    pub fn wait_gone(&self, limit: Duration) -> bool {
        let log = lock(&self.shared.log);
        let waited = self.shared.gone.wait_timeout_while(log, limit, |log| log.here > 0);
        !waited.unwrap_or_else(PoisonError::into_inner).1.timed_out()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop = None;
        // A thread that panicked has ended all the same.
        let apps = self.accepting.take().and_then(|accepting| accepting.join().ok());
        for app in apps.unwrap_or_default() {
            if let Some(link) = app.link.upgrade() {
                link.shut();
            }
            for thread in app.both {
                let _ = thread.join();
            }
        }
        // Gone already when its folder was removed.
        let _ = std::fs::remove_file(&self.socket);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Takes apps in until the other end of `stopped` is closed, and returns the
/// threads that may still run.
fn accept(
    listener: &UnixListener,
    server: &Path,
    stopped: &OwnedFd,
    shared: &Arc<Shared>,
) -> Vec<Threads> {
    let mut apps: Vec<Threads> = Vec::new();
    for number in 1.. {
        let mut fds = [
            PollFd::new(listener.as_fd(), libc::POLLIN),
            PollFd::new(stopped.as_fd(), libc::POLLIN),
        ];
        match poll(&mut fds, None) {
            Ok(_) if fds[1].revents() != 0 => break,
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                eprintln!("wire-times: cannot wait for apps: {error}");
                break;
            }
        }
        apps.retain(|app| !app.both.iter().all(JoinHandle::is_finished));
        match listener.accept().and_then(|(app, _)| join(app, server, number, shared)) {
            Ok(threads) => apps.push(threads),
            Err(error) => {
                eprintln!(
                    "wire-times: app {number} was not joined with {}: {error}",
                    server.display()
                );
                // What failed may fail again at once, as when no descriptor
                // is free.
                if wait_readable(stopped, Duration::from_millis(100)).unwrap_or(true) {
                    break;
                }
            }
        }
    }
    apps
}

/// Connects `app` to the window server and starts its two threads.
fn join(app: UnixStream, server: &Path, number: u32, shared: &Arc<Shared>) -> io::Result<Threads> {
    let server = UnixStream::connect(server)?;
    let parser = Mutex::new(Parser::new());
    let gone = AtomicBool::new(false);
    let link = Arc::new(Link { number, app, server, parser, gone });
    let start = |side: Side, name: &str| {
        let (link, shared) = (Arc::clone(&link), Arc::clone(shared));
        std::thread::Builder::new().name(name.into()).spawn(move || pump(&link, side, &shared))
    };
    {
        let mut log = lock(&shared.log);
        log.passed.push(Passed { at_ns: monotonic_ns(), app: number, what: What::Came });
        log.here += 1;
    }
    let both = start(Side::App, "from app")
        .and_then(|first| match start(Side::Server, "from server") {
            Ok(second) => Ok([first, second]),
            Err(error) => {
                link.shut();
                let _ = first.join();
                Err(error)
            }
        })
        .inspect_err(|_| went(&link, shared))?;
    Ok(Threads { link: Arc::downgrade(&link), both })
}

/// Notes that the app of `link` went, once.
fn went(link: &Link, shared: &Shared) {
    if link.gone.swap(true, Ordering::Relaxed) {
        return;
    }
    let mut log = lock(&shared.log);
    log.passed.push(Passed { at_ns: monotonic_ns(), app: link.number, what: What::Went });
    log.here -= 1;
    shared.gone.notify_all();
}

/// Sends on what `side` of `link` sends, until it or the other end goes.
fn pump(link: &Link, side: Side, shared: &Shared) {
    let (from, to) = match side {
        Side::App => (&link.app, &link.server),
        Side::Server => (&link.server, &link.app),
    };
    let mut buffer = vec![0; READ];
    let mut fds: Vec<OwnedFd> = Vec::with_capacity(FDS_MAX);
    loop {
        let length = match receive_with_fds(from, &mut buffer, &mut fds, FDS_MAX) {
            Ok(0) => break,
            Ok(length) => length,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let read_at = monotonic_ns();
        read(link, side, &buffer[..length], read_at, shared);
        if let Err(error) = send(to, &buffer[..length], &fds) {
            if matches!(error.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset) {
                // The end that took no more is gone. What it said last is
                // still on its way to the other, and the thread that carries
                // it ends both once it has read it all.
                return;
            }
            // Both are there and one would wait for what was lost.
            break;
        }
        fds.clear();
    }
    went(link, shared);
    link.shut();
}

/// Notes what `bytes`, read at `read_at`, say.
fn read(link: &Link, side: Side, bytes: &[u8], read_at: u64, shared: &Shared) {
    let mut parser = lock(&link.parser);
    // What goes to the app is noted when it is about to be sent on.
    let at_ns = match side {
        Side::App => read_at,
        Side::Server => monotonic_ns(),
    };
    let app = link.number;
    let read = parser.read(side, bytes, &shared.surfaces, &mut |what| {
        lock(&shared.log).passed.push(Passed { at_ns, app, what });
    });
    if let Err(Broken) = read {
        eprintln!(
            "wire-times: app {app} or its window server sent a message header that cannot be; \
             its bytes still pass, but its times are no longer read"
        );
    }
}

fn send(to: &UnixStream, bytes: &[u8], fds: &[OwnedFd]) -> io::Result<()> {
    // No descriptors, which is nearly every send, takes no list of them.
    let borrowed: Vec<BorrowedFd<'_>> = fds.iter().map(AsFd::as_fd).collect();
    loop {
        match send_with_fds(to, bytes, &borrowed) {
            // Nothing went: a signal came before the first byte.
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            sent => return sent,
        }
    }
}

#[cfg(test)]
mod tests;
