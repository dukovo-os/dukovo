// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull-dns`: the name server of Podman's networks, in aardvark-dns's
//! place (hull-dns(8)).
//!
//! It reads the folder of files that `hull-network` writes
//! ([`files`], aardvark-dns's format), and for each network that has
//! containers it serves the containers' names on port 53 of the network's
//! gateway, over UDP and TCP, from a network space of its own that holds
//! the name server's place on the network's segment ([`kernel`]). What
//! the network does not hold goes to the servers the network or the
//! container names, and without any to the machine's resolver, through
//! the program's own network ([`server`]).
//!
//! It goes to the background once it is serving, as aardvark-dns does,
//! and says on its standard error, to whoever started it, why it could
//! not; after that it says what it has to in the system's log (`log -t
//! hull-dns`). `--network` names the network that its starter is setting
//! up: a failure to serve that one ends the start, where another network
//! that cannot be served is only said. The process number is in
//! `aardvark.pid` in the folder, locked for as long as the server runs
//! ([`control`]).
//!
//! SIGHUP reads the files again, SIGTERM ends it. A reload is answered to
//! each process that asked for it ([`files::Directory::request`]), and when
//! no file holds a container the server ends: it holds the folder's lock
//! while it decides, takes its sockets and its pid file away, and lets go.
//! Where to look when it misbehaves: `log -t hull-dns`, the files in the
//! folder, and `hull network list` for the segment.

pub mod answer;
pub mod control;
pub mod files;
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
mod kernel;
pub mod server;

use std::fs::File;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sysapi::fd::{self, NULL_DEVICE, Standard};
use sysapi::poll::{PollFd, poll};
use sysapi::process::{self, Fork};
use sysapi::signal::{self, Caught};

use crate::args::{Arg, Args};
use crate::logger;
use crate::util::{self, Fail, fail, usage};
use control::PidFile;
use files::{Directory, PID_FILE, Problem, Request};
use server::{Binder, Relay, Servers};

/// The machine's resolver, which questions that no server is named for go
/// to.
const RESOLVER: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(127, 0, 0, 53), 53));
/// How long the server waits after the wait for a signal has failed, so
/// that the failure does not become a loop with nothing in it.
const SIGNAL_WAIT_RETRY: Duration = Duration::from_secs(1);
/// What the server calls itself in the log.
const LOG_TAG: &str = "hull-dns";
/// syslog(3)'s error level.
const ERROR: u8 = 3;
/// syslog(3)'s warning level.
const WARNING: u8 = 4;

static RELOAD: Caught = Caught::new();
static TERMINATE: Caught = Caught::new();
/// Whether the program is in the background, where what it says goes to
/// the log: its standard error is the null device.
static BACKGROUND: AtomicBool = AtomicBool::new(false);

const USAGE: &str =
    "usage: hull-dns --config DIR [--network NAME] [--foreground] [--resolver ADDRESS:PORT]";

/// What the command line asked for.
#[derive(Debug, PartialEq, Eq)]
enum Action {
    Version,
    Run { config: PathBuf, network: Option<String>, foreground: bool, resolver: SocketAddr },
}

/// The `hull-dns` program: `main` of the tool table.
///
/// # Errors
///
/// Why it could not be started, or a mistake in the command line.
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    match action(args)? {
        Action::Version => {
            println!("hull-dns {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        Action::Run { config, network, foreground, resolver } => run(
            &Directory::new(config),
            network.as_deref(),
            foreground,
            resolver,
            &mut kernel::KernelBinder,
        ),
    }
}

fn action(args: &mut Args) -> Result<Action, Fail> {
    let mut config = None;
    let mut network = None;
    let mut foreground = false;
    let mut resolver = RESOLVER;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(ref name) if name == "version" => return Ok(Action::Version),
            Arg::Long(ref name) if name == "config" => config = Some(PathBuf::from(args.value()?)),
            Arg::Short('c') => config = Some(PathBuf::from(args.value()?)),
            Arg::Long(ref name) if name == "network" => network = Some(args.text()?),
            Arg::Long(ref name) if name == "foreground" => foreground = true,
            Arg::Short('f') => foreground = true,
            Arg::Long(ref name) if name == "resolver" => {
                let text = args.text()?;
                resolver = text
                    .parse()
                    .map_err(|_| usage(format!("'{text}' is not an address and a port")))?;
            }
            other => return Err(args.unknown(&other)),
        }
    }
    let config = config.ok_or_else(|| usage(format!("--config is needed\n{USAGE}")))?;
    Ok(Action::Run { config, network, foreground, resolver })
}

/// Says `text` at syslog level `level`: on the standard error until the
/// program is in the background, and in the log after.
fn say(level: u8, text: &str) {
    if BACKGROUND.load(Ordering::Acquire) {
        // The log is the one place left to say that the log cannot be
        // written to.
        let _ = logger::log(LOG_TAG, level, text);
    } else {
        eprintln!("hull-dns: {text}");
    }
}

/// What is wrong with `network`, in lines, or nothing.
fn about(problems: &[Problem], network: &str) -> String {
    let lines: Vec<&str> = problems
        .iter()
        .filter(|problem| problem.network == network)
        .map(|problem| problem.why.as_str())
        .collect();
    lines.join("\n")
}

/// Takes the pid file of a server that did not start away. The failure
/// that is told is the one that matters; a file left behind is no
/// server's, since nobody holds its lock.
fn forget(pid_file: PidFile) {
    let _ = pid_file.remove();
}

/// Catches the signals the server answers to, and gives the pipe that
/// each of them writes a byte to, so that the wait for one is a wait for
/// the pipe and a signal that comes between two looks is not lost.
fn catch_signals() -> Result<OwnedFd, Fail> {
    let (read, write) = fd::pipe().map_err(|error| util::failed(&"hull-dns: a pipe", error))?;
    for end in [&read, &write] {
        fd::set_nonblocking(end, true).map_err(|error| util::failed(&"hull-dns: a pipe", error))?;
    }
    let for_reload = write.try_clone().map_err(|error| util::failed(&"hull-dns: a pipe", error))?;
    RELOAD.wake_through(for_reload).map_err(|error| util::failed(&"hull-dns: signals", error))?;
    TERMINATE.wake_through(write).map_err(|error| util::failed(&"hull-dns: signals", error))?;
    for (number, caught) in
        [(libc::SIGHUP, &RELOAD), (libc::SIGTERM, &TERMINATE), (libc::SIGINT, &TERMINATE)]
    {
        signal::catch(number, caught, 0)
            .map_err(|error| util::failed(&"hull-dns: signals", error))?;
    }
    // A client that goes away must not end the server.
    signal::ignore(libc::SIGPIPE).map_err(|error| util::failed(&"hull-dns: signals", error))?;
    Ok(read)
}

/// Serves the files of `directory` until SIGTERM, and `network`, the one
/// being set up if there is one, must be served for it to start.
fn run(
    directory: &Directory,
    network: Option<&str>,
    foreground: bool,
    resolver: SocketAddr,
    binder: &mut dyn Binder,
) -> Result<i32, Fail> {
    let wake = catch_signals()?;
    if foreground {
        return serve(directory, network, resolver, binder, &wake, None);
    }
    // The fork is made before any thread: the parent waits for the child
    // to say it serves, and gives its failure to whoever started it.
    let (read, write) = fd::pipe().map_err(|error| util::failed(&"hull-dns: a pipe", error))?;
    match process::fork().map_err(|error| util::failed(&"hull-dns: the fork", error))? {
        Fork::Parent(_) => {
            drop(write);
            wait_for_child(read)
        }
        Fork::Child => {
            drop(read);
            let status = match serve(directory, network, resolver, binder, &wake, Some(write)) {
                Ok(status) => status,
                Err(failure) => {
                    say(ERROR, &failure.message);
                    1
                }
            };
            process::exit_now(status)
        }
    }
}

/// What the child says: `+` once it serves, or `-` and why it cannot.
fn wait_for_child(read: OwnedFd) -> Result<i32, Fail> {
    let mut said = Vec::new();
    File::from(read)
        .read_to_end(&mut said)
        .map_err(|error| util::failed(&"hull-dns: the pipe to the server", error))?;
    // A child that ended without a word closed the pipe and said nothing.
    match said.split_first() {
        Some((b'+', _)) => Ok(0),
        Some((b'-', why)) => Err(fail(String::from_utf8_lossy(why).trim().to_owned())),
        _ => Err(fail("the name server ended before it served".into())),
    }
}

/// Ends the start with `why`: told down `ready` to the process that
/// started the server, which says it, so that the child's status is 1 and
/// nothing else is said. With no `ready`, the failure is the program's.
fn cannot_start(ready: Option<OwnedFd>, why: String) -> Result<i32, Fail> {
    let Some(ready) = ready else { return Err(fail(why)) };
    match File::from(ready).write_all(format!("-{why}").as_bytes()) {
        Ok(()) => Ok(1),
        // A starter that is gone has nobody to tell: it is said here.
        Err(_) => Err(fail(why)),
    }
}

/// Goes to the background: a session of its own, and the null device for
/// the standard descriptors, which are the starter's, so that what waits
/// for them to end can go on.
fn detach() -> Result<(), String> {
    process::new_session()
        .map_err(|error| format!("a session of its own: {}", util::strip_os_error(&error)))?;
    let null = File::options()
        .read(true)
        .write(true)
        .open(NULL_DEVICE)
        .map_err(|error| format!("{NULL_DEVICE}: {}", util::strip_os_error(&error)))?;
    for which in [Standard::Input, Standard::Output, Standard::Error] {
        fd::redirect(which, &null).map_err(|error| {
            format!("the standard descriptors: {}", util::strip_os_error(&error))
        })?;
    }
    BACKGROUND.store(true, Ordering::Release);
    Ok(())
}

/// The child's life: serve each network, say so on `ready`, the pipe the
/// parent waits on, and keep up until told to end. The status is 1 after
/// a failure to start that was told down `ready`.
fn serve(
    directory: &Directory,
    network: Option<&str>,
    resolver: SocketAddr,
    binder: &mut dyn Binder,
    wake: &OwnedFd,
    ready: Option<OwnedFd>,
) -> Result<i32, Fail> {
    let relay = Relay { resolver, port: server::PORT, total: server::RELAY_TOTAL };
    let mut daemon = match Daemon::start(directory, network, relay, binder) {
        Ok(daemon) => daemon,
        Err(why) => return cannot_start(ready, why),
    };
    if let Some(ready) = ready {
        if let Err(why) = detach() {
            daemon.finish(None);
            return cannot_start(Some(ready), why);
        }
        // A starter that is gone has no use for the word: the server
        // serves on.
        let _ = File::from(ready).write_all(b"+");
    }
    loop {
        wait_for_signal(wake);
        if TERMINATE.is_set() {
            let lock = daemon.directory.lock().inspect_err(|error| {
                say(ERROR, &format!("the folder cannot be locked to end: {error}"));
            });
            daemon.finish(lock.ok());
            return Ok(0);
        }
        if RELOAD.take()
            && let Next::Stop(lock) = daemon.reload()
        {
            daemon.finish(Some(lock));
            return Ok(0);
        }
    }
}

/// Waits until a signal has written to the pipe `wake`, and empties it.
fn wait_for_signal(wake: &OwnedFd) {
    let mut fds = [PollFd::new(wake.as_fd(), libc::POLLIN)];
    match poll(&mut fds, None) {
        Ok(_) => {}
        // The signal that interrupted the wait wrote its byte as well.
        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
        Err(error) => {
            say(ERROR, &format!("it cannot wait for a signal: {error}"));
            std::thread::sleep(SIGNAL_WAIT_RETRY);
        }
    }
    let mut bytes = [0u8; 64];
    while fd::read(wake, &mut bytes).is_ok_and(|count| count > 0) {}
}

/// What the loop does after a reload.
enum Next {
    /// Goes on serving.
    Serve,
    /// Ends, with the folder's lock held until it has.
    Stop(File),
}

/// The server: the networks it serves and the pid file that shows it is
/// running.
struct Daemon<B: Binder> {
    directory: Directory,
    servers: Servers<B>,
    pid_file: PidFile,
}

impl<B: Binder> Daemon<B> {
    /// Locks the pid file and serves each network of the files. A network
    /// that cannot be served is said, and fails the start only if it is
    /// `network`.
    ///
    /// # Errors
    ///
    /// Why the server cannot start, in a line or more.
    fn start(
        directory: &Directory,
        network: Option<&str>,
        relay: Relay,
        binder: B,
    ) -> Result<Daemon<B>, String> {
        let pid_file = PidFile::take(directory).map_err(|error| {
            if error.kind() == std::io::ErrorKind::WouldBlock {
                format!("a name server runs for {} already", directory.path().display())
            } else {
                format!("{}: {}", directory.path().display(), util::strip_os_error(&error))
            }
        })?;
        let mut servers = Servers::new(binder, relay);
        let (networks, mut problems) = match directory.read() {
            Ok(found) => found,
            Err(error) => {
                forget(pid_file);
                return Err(format!(
                    "{} cannot be read: {}",
                    directory.path().display(),
                    util::strip_os_error(&error)
                ));
            }
        };
        problems.extend(servers.serve(&networks));
        if let Some(why) = network.map(|name| about(&problems, name)).filter(|why| !why.is_empty())
        {
            forget(pid_file);
            return Err(why);
        }
        for problem in &problems {
            say(WARNING, &problem.why);
        }
        Ok(Daemon { directory: directory.clone(), servers, pid_file })
    }

    /// Reads the files again, answers the requests that were made before,
    /// and decides whether the server ends: it does when no file holds a
    /// container, and the folder's lock is held while it decides.
    fn reload(&mut self) -> Next {
        // The requests are listed before the files are read: a request
        // made before the signal is answered by a read that came after it.
        let requests = self.directory.requests().unwrap_or_else(|error| {
            say(ERROR, &format!("the requests cannot be listed: {error}"));
            Vec::new()
        });
        let (networks, mut problems) = match self.directory.read() {
            Ok(found) => found,
            Err(error) => {
                let why = format!("the files cannot be read: {error}");
                say(ERROR, &why);
                self.answer_all(&requests, &why);
                return Next::Serve;
            }
        };
        problems.extend(self.servers.serve(&networks));
        for problem in &problems {
            say(WARNING, &problem.why);
        }
        for request in &requests {
            self.answer(request, &about(&problems, &request.network));
        }
        if networks.is_empty() { self.stop_if_idle() } else { Next::Serve }
    }

    fn answer(&self, request: &Request, why: &str) {
        if let Err(error) = self.directory.answer(request, why) {
            say(ERROR, &format!("process {} cannot be answered: {error}", request.pid));
        }
    }

    fn answer_all(&self, requests: &[Request], why: &str) {
        for request in requests {
            self.answer(request, why);
        }
    }

    /// Decides under the folder's lock whether the server ends, since a
    /// process that holds it is putting a container on a network and will
    /// signal the server: the files are read again once it has the lock.
    fn stop_if_idle(&self) -> Next {
        let lock = match self.directory.lock() {
            Ok(lock) => lock,
            Err(error) => {
                say(ERROR, &format!("the folder cannot be locked: {error}"));
                return Next::Serve;
            }
        };
        match self.directory.read() {
            Ok((networks, _)) if networks.is_empty() => Next::Stop(lock),
            Ok(_) => Next::Serve,
            Err(error) => {
                say(ERROR, &format!("the files cannot be read: {error}"));
                Next::Serve
            }
        }
    }

    /// Ends the server: the sockets and the network spaces go, so that
    /// port 53 of each gateway is the machine's again, then the pid file,
    /// and last the lock the caller holds, if it has one.
    fn finish(self, lock: Option<File>) {
        let Daemon { servers, pid_file, .. } = self;
        drop(servers);
        if let Err(error) = pid_file.remove() {
            say(ERROR, &format!("{} cannot be removed: {error}", PID_FILE));
        }
        drop(lock);
    }
}

#[cfg(test)]
mod tests;
