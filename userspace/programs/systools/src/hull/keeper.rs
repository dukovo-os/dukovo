// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keeper (`hull keeper`, ADR 0635): the process that holds a
//! container's objects for its life, which `create` starts last and the
//! other commands ask over the `SOCK_SEQPACKET` socket `keeper` in the
//! state folder.
//!
//! It holds process 1, made and set up but not run, the view, the domain,
//! the number space, user map and host name, and linuxd's endpoint,
//! connection and root, in the slots `assemble.rs` names. A command asks
//! it one record for each connection:
//!
//! - `start`: it looks for the program in the view and execs it in
//!   process 1, from `process.json` in the state folder;
//! - `view`: it answers with the view as a descriptor, for `exec`; a
//!   socket carries files and folders, not domains, endpoints or
//!   processes;
//! - `kill N`: it sends signal N to every process of the domain but
//!   linuxd (`kill --all`);
//! - `stop`: it stops the domain, drops process 1 if it never ran, and
//!   ends (`delete`, and `kill` of a container that has not started);
//! - `update ...`: it sets the domain's limits (`update`).
//!
//! It answers `ok`, or `error` and why, and answers only the person it
//! runs for (`socket_state`'s user). It starts linuxd again when it ends,
//! with `--again`, at most [`RESTARTS`] times a minute. When process 1
//! has ended it stops the domain, so that what process 1 left running
//! ends with it as a Linux namespace's processes end with its init, and
//! ends itself. Its messages are in `keeper.log` in the state folder.

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use socket2::{Domain, SockAddr, Socket, Type};

use super::plan::{IoLimits, Limits};

/// The socket's name in the state folder.
pub const SOCKET: &str = "keeper";
/// The file `create` writes the program to start in.
pub const PROGRAM: &str = "process.json";
/// How many times linuxd is started again in a minute before the keeper
/// gives up on it.
pub const RESTARTS: usize = 5;
/// How long a command waits for the keeper's answer: `start` waits for an
/// exec, which reads the program from the root filesystem.
const ANSWER_TIME: Duration = Duration::from_secs(30);
/// The longest request or answer.
const RECORD: usize = 4096;

/// What a command asks the keeper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Start,
    View,
    Kill(i32),
    Stop,
    Update(Limits),
}

impl Request {
    /// The request as the record that carries it.
    #[must_use]
    pub fn line(&self) -> String {
        match self {
            Request::Start => "start".into(),
            Request::View => "view".into(),
            Request::Kill(signal) => format!("kill {signal}"),
            Request::Stop => "stop".into(),
            Request::Update(limits) => format!("update {}", encode_limits(limits)),
        }
    }

    /// The request a record carries.
    ///
    /// # Errors
    ///
    /// A record that is no request.
    pub fn parse(line: &str) -> Result<Request, String> {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match (word, rest) {
            ("start", "") => Ok(Request::Start),
            ("view", "") => Ok(Request::View),
            ("stop", "") => Ok(Request::Stop),
            ("kill", signal) => {
                signal.parse().map(Request::Kill).map_err(|_| format!("no signal: {signal}"))
            }
            ("update", limits) => decode_limits(limits).map(Request::Update),
            _ => Err(format!("no request: {line}")),
        }
    }
}

/// The limits `update` sets, as eight words: the CPU weight, the memory
/// limit in pages, the thread limit, the disk weight and the four rates,
/// `-` for each left as it is.
#[must_use]
pub fn encode_limits(limits: &Limits) -> String {
    let io = &limits.io;
    let words = [
        limits.cpu_weight.map(u64::from),
        limits.memory_pages,
        limits.threads,
        io.weight.map(u64::from),
        io.read_bytes,
        io.write_bytes,
        io.read_ios,
        io.write_ios,
    ];
    words.map(|word| word.map_or_else(|| "-".to_string(), |n| n.to_string())).join(" ")
}

/// The limits [`encode_limits`] wrote.
///
/// # Errors
///
/// Words that are not eight numbers or `-`.
pub fn decode_limits(text: &str) -> Result<Limits, String> {
    let words: Vec<Option<u64>> = text
        .split(' ')
        .map(|word| match word {
            "-" => Ok(None),
            number => number.parse().map(Some).map_err(|_| format!("no limit: {number}")),
        })
        .collect::<Result<_, _>>()?;
    let [weight, pages, threads, io_weight, read_bytes, write_bytes, read_ios, write_ios] =
        words[..]
    else {
        return Err(format!("not eight limits: {text}"));
    };
    let narrow = |n: Option<u64>| n.map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    Ok(Limits {
        cpu_weight: narrow(weight),
        memory_pages: pages,
        threads,
        io: IoLimits { weight: narrow(io_weight), read_bytes, write_bytes, read_ios, write_ios },
    })
}

/// The socket of the container whose state folder is `dir`.
#[must_use]
pub fn socket(dir: &Path) -> PathBuf {
    dir.join(SOCKET)
}

/// A record socket's end as the stream type that `sysapi::net` sends and
/// receives descriptors on; the records keep their bounds.
fn connection(socket: Socket) -> UnixStream {
    UnixStream::from(OwnedFd::from(socket))
}

/// Asks the keeper of the container in `dir`: the descriptor that came
/// with the answer, for `view`.
///
/// # Errors
///
/// `None` when no keeper answers (it has ended with the container), or
/// `Some` of the keeper's refusal.
pub fn ask(dir: &Path, request: &Request) -> Result<Option<OwnedFd>, Option<String>> {
    let address = SockAddr::unix(socket(dir)).map_err(|_| None)?;
    let client = Socket::new(Domain::UNIX, Type::SEQPACKET, None).map_err(|_| None)?;
    client.connect(&address).map_err(|_| None)?;
    let stream = connection(client);
    let _ = stream.set_read_timeout(Some(ANSWER_TIME));
    sysapi::net::send_with_fds(&stream, request.line().as_bytes(), &[])
        .map_err(|error| Some(format!("asking the keeper: {error}")))?;
    let mut fds = Vec::new();
    let mut record = vec![0u8; RECORD];
    let read = sysapi::net::receive_with_fds(stream.as_fd(), &mut record, &mut fds, 1)
        .map_err(|error| Some(format!("the keeper's answer: {error}")))?;
    let text = String::from_utf8_lossy(&record[..read]);
    match text.split_once(' ').unwrap_or((&text, "")) {
        ("ok", _) => Ok(fds.pop()),
        ("error", why) => Err(Some(why.to_string())),
        // It ended while answering.
        ("", _) => Err(None),
        _ => Err(Some(format!("the keeper answered {text:?}"))),
    }
}

/// The keeper's listening socket at `path`, which takes the place of one
/// a keeper before it left.
fn listen(path: &Path) -> io::Result<Socket> {
    let _ = std::fs::remove_file(path);
    let listener = Socket::new(Domain::UNIX, Type::SEQPACKET, None)?;
    listener.bind(&SockAddr::unix(path)?)?;
    listener.listen(8)?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// Reads one request from a connection.
fn request_of(stream: &UnixStream) -> Result<Request, String> {
    let mut record = vec![0u8; RECORD];
    let read = sysapi::net::receive_with_fds(stream.as_fd(), &mut record, &mut Vec::new(), 0)
        .map_err(|error| error.to_string())?;
    Request::parse(String::from_utf8_lossy(&record[..read]).trim_end())
}

/// Answers on a connection, with `fd` if there is one.
fn answer(stream: &UnixStream, result: &Result<(), String>, fd: Option<&OwnedFd>) {
    let line = match result {
        Ok(()) => "ok".to_string(),
        Err(why) => format!("error {why}"),
    };
    let fds: Vec<_> = fd.map(AsFd::as_fd).into_iter().collect();
    // The asker may have gone; it has its answer or none.
    let _ = sysapi::net::send_with_fds(stream, line.as_bytes(), &fds);
}

/// Starts of linuxd within the last minute, which [`RESTARTS`] bounds.
#[derive(Debug, Default)]
pub struct Restarts(Vec<Instant>);

impl Restarts {
    /// Whether linuxd may start again at `now`, which is then counted.
    pub fn allow(&mut self, now: Instant) -> bool {
        self.0.retain(|&at| now.duration_since(at) < Duration::from_secs(60));
        if self.0.len() >= RESTARTS {
            return false;
        }
        self.0.push(now);
        true
    }
}

pub use running::run;

/// The keeper itself, which only Dukovo runs: its kernel calls fail on
/// the host.
mod running {
    use std::fs;
    use std::os::fd::{AsFd, OwnedFd};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use radix_abi::{capability, file, resource_domain, startup};
    use socket2::Socket;
    use sysapi::poll::{PollFd, poll};

    use super::{PROGRAM, Request, Restarts, answer, connection, listen, request_of, socket};
    use crate::hull::assemble::{
        self, Daemon, KEEPER_CONNECTION, KEEPER_ENDPOINT, KEEPER_FIRST, KEEPER_FS_ROOT,
        KEEPER_LINUXD, KEEPER_LINUXD_ROOT, KEEPER_VIEW, Kernel, Program, System,
    };
    use crate::hull::plan::Limits;
    use crate::sys::{SYS, slot_of, status_name};
    use crate::util::{Fail, fail};

    /// How long the keeper waits between looks when nothing happens.
    const TICK: Duration = Duration::from_secs(1);

    /// What the keeper holds and watches.
    struct Keeper {
        kernel: Kernel,
        dir: PathBuf,
        daemon: Daemon,
        /// linuxd's number now, and the file that says it ended.
        linuxd: u64,
        linuxd_end: Option<OwnedFd>,
        restarts: Restarts,
        /// Process 1's number, and once it runs the file that says it
        /// ended.
        first: u64,
        first_end: Option<OwnedFd>,
        started: bool,
        view: OwnedFd,
        /// The descriptors linuxd is started from, kept open.
        _held: Vec<OwnedFd>,
        done: bool,
    }

    /// `hull keeper`: holds the container whose state folder is `dir`
    /// until its process 1 has ended, or `delete` stops it.
    ///
    /// # Errors
    ///
    /// When the descriptors `create` gives are not there, or the socket
    /// cannot be made.
    pub fn run(dir: &Path, linuxd: u64, mounts: &str) -> Result<i32, Fail> {
        // Out of the terminal's session and its signals, which are the
        // container's to take.
        let _ = sysapi::process::new_session();
        for signal in [libc::SIGPIPE, libc::SIGHUP, libc::SIGINT, libc::SIGQUIT] {
            // sigaction fails only for a number that is no signal.
            let _ = sysapi::signal::ignore(signal);
        }
        let mut fds = Vec::new();
        for n in [KEEPER_CONNECTION, KEEPER_FS_ROOT, KEEPER_VIEW, KEEPER_LINUXD_ROOT, KEEPER_LINUXD]
        {
            let fd = sysapi::fd::handed_down(n.cast_signed())
                .map_err(|error| fail(format!("descriptor {n}: {error}")))?;
            fds.push(fd);
        }
        let slot = |fd: &OwnedFd| sysapi::kernel::slot_of(fd);
        let daemon = Daemon {
            domain: startup::SLOT_DOMAIN,
            numbers: startup::SLOT_NUMBERS,
            users: startup::SLOT_USERS,
            host: startup::SLOT_HOST,
            endpoint: KEEPER_ENDPOINT,
            connection: slot(&fds[0]),
            fs_root: slot(&fds[1]),
            root: slot(&fds[3]),
            program: slot(&fds[4]),
            stdio: [slot_of(0), slot_of(1), slot_of(2)],
            mounts_file: mounts.into(),
        };
        let view = fds.remove(2);
        let mut kernel = Kernel::new();
        let first = kernel.number(KEEPER_FIRST).map_err(fail)?;
        let path = socket(dir);
        let listener =
            listen(&path).map_err(|error| fail(format!("{}: {error}", path.display())))?;
        let mut keeper = Keeper {
            kernel,
            dir: dir.to_path_buf(),
            daemon,
            linuxd,
            linuxd_end: Kernel::process_file(linuxd).ok(),
            restarts: Restarts::default(),
            first,
            first_end: None,
            started: false,
            view,
            _held: fds,
            done: false,
        };
        eprintln!("hull keeper: holding the container; process 1 is {first}, linuxd {linuxd}");
        while !keeper.done {
            keeper.turn(&listener);
        }
        let _ = fs::remove_file(&path);
        eprintln!("hull keeper: done");
        Ok(0)
    }

    impl Keeper {
        /// Waits for a request or an end, and acts on it.
        fn turn(&mut self, listener: &Socket) {
            let mut fds = [
                PollFd::new(listener.as_fd(), libc::POLLIN),
                PollFd::optional(self.first_end.as_ref().map(AsFd::as_fd), libc::POLLIN),
                PollFd::optional(self.linuxd_end.as_ref().map(AsFd::as_fd), libc::POLLIN),
            ];
            if poll(&mut fds, Some(TICK)).is_err() {
                return;
            }
            let [asked, first, daemon] = fds.map(|fd| fd.revents() != 0);
            if first {
                eprintln!("hull keeper: process 1 has ended; stopping what is left of it");
                let _ = resource_domain::stop(&SYS, startup::SLOT_DOMAIN);
                self.done = true;
                return;
            }
            if daemon {
                self.linuxd_ended();
            }
            if asked {
                while let Ok((client, _)) = listener.accept() {
                    self.serve(&connection(client));
                    if self.done {
                        break;
                    }
                }
            }
        }

        /// linuxd ended: it is started again unless it has too often.
        fn linuxd_ended(&mut self) {
            self.linuxd_end = None;
            // The linuxd a keeper started is its child, to be waited for.
            if let Ok(pid) = libc::pid_t::try_from(self.linuxd) {
                let _ = sysapi::process::try_wait(pid);
            }
            if !self.restarts.allow(Instant::now()) {
                eprintln!(
                    "hull keeper: linuxd ended {} times in a minute; the container goes on \
                     without it",
                    super::RESTARTS + 1
                );
                return;
            }
            match assemble::start_linuxd(&mut self.kernel, &self.daemon, true) {
                Ok(number) => {
                    eprintln!("hull keeper: linuxd ended; started it again as {number}");
                    self.linuxd = number;
                    self.linuxd_end = Kernel::process_file(number).ok();
                }
                Err(why) => eprintln!("hull keeper: linuxd ended, and starting it again: {why}"),
            }
        }

        /// Answers one connection.
        fn serve(&mut self, stream: &std::os::unix::net::UnixStream) {
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let own = sysapi::process::uid();
            let peer = file::socket_state(&SYS, sysapi::kernel::slot_of(stream));
            if !peer.is_ok_and(|state| state.user == own) {
                let refused = Err("the keeper answers its container's owner alone".into());
                return answer(stream, &refused, None);
            }
            let request = match request_of(stream) {
                Ok(request) => request,
                Err(why) => return answer(stream, &Err(why), None),
            };
            let result = match &request {
                Request::View => return answer(stream, &Ok(()), Some(&self.view)),
                Request::Start => self.start(),
                Request::Kill(signal) => self.kill_all(*signal),
                Request::Stop => {
                    self.stop();
                    Ok(())
                }
                Request::Update(limits) => update(&mut self.kernel, limits),
            };
            if let Err(why) = &result {
                eprintln!("hull keeper: {}: {why}", request.line());
            }
            answer(stream, &result, None);
        }

        /// Execs the container's program in process 1.
        fn start(&mut self) -> Result<(), String> {
            if self.started {
                return Err("the container has started already".into());
            }
            let path = self.dir.join(PROGRAM);
            let text = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            let program: Program = serde_json::from_slice(&text)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let view = sysapi::kernel::slot_of(&self.view);
            assemble::exec_in_view(&mut self.kernel, view, KEEPER_FIRST, &program)?;
            self.started = true;
            self.first_end = Kernel::process_file(self.first).ok();
            eprintln!("hull keeper: started {} in process 1", program.args[0]);
            Ok(())
        }

        /// Sends `signal` to every process of the domain but linuxd.
        fn kill_all(&self, signal: i32) -> Result<(), String> {
            for pid in Kernel::domain_processes(startup::SLOT_DOMAIN)? {
                if pid == self.linuxd {
                    continue;
                }
                if let Ok(pid) = libc::pid_t::try_from(pid) {
                    // One may have ended since the list was read.
                    let _ = sysapi::process::kill(pid, signal);
                }
            }
            Ok(())
        }

        /// Stops the domain, drops process 1 if it never ran, and ends.
        fn stop(&mut self) {
            let _ = resource_domain::stop(&SYS, startup::SLOT_DOMAIN);
            if !self.started {
                let _ = capability::delete(&SYS, KEEPER_FIRST);
            }
            self.done = true;
        }
    }

    /// Sets the domain's limits that `limits` has.
    fn update(kernel: &mut Kernel, limits: &Limits) -> Result<(), String> {
        let domain = startup::SLOT_DOMAIN;
        let said = |what: &'static str| {
            move |status: radix_abi::Status| format!("{what}: {}", status_name(status.0))
        };
        if let Some(weight) = limits.cpu_weight {
            resource_domain::set_weight(&SYS, domain, weight).map_err(said("its CPU weight"))?;
        }
        if let Some(pages) = limits.memory_pages {
            resource_domain::set_limit(&SYS, domain, pages).map_err(said("its memory limit"))?;
        }
        let (threads, io) = assemble::domain_settings(limits);
        if let Some(threads) = threads {
            kernel.set_threads(domain, threads)?;
        }
        if let Some((weight, rates)) = io {
            kernel.set_io(domain, weight, rates)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_go_as_records_and_come_back_the_same() {
        let limits = Limits {
            cpu_weight: Some(50),
            memory_pages: Some(16384),
            threads: None,
            io: IoLimits { weight: Some(100), read_bytes: Some(1), ..IoLimits::default() },
        };
        for request in [
            Request::Start,
            Request::View,
            Request::Kill(9),
            Request::Stop,
            Request::Update(limits.clone()),
            Request::Update(Limits::default()),
        ] {
            assert_eq!(Request::parse(&request.line()).unwrap(), request);
        }
        assert_eq!(Request::Update(limits).line(), "update 50 16384 - 100 1 - - -");
        assert!(Request::parse("kill TERM").is_err());
        assert!(Request::parse("update 1 2").is_err());
        assert!(Request::parse("dance").is_err());
    }

    #[test]
    fn linuxd_starts_again_five_times_a_minute() {
        let mut restarts = Restarts::default();
        let now = Instant::now();
        assert!((0..RESTARTS).all(|_| restarts.allow(now)));
        assert!(!restarts.allow(now));
        assert!(restarts.allow(now + Duration::from_secs(61)));
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hull-keeper-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_answer_carries_its_descriptor_and_a_refusal_its_reason() {
        let dir = folder("answer");
        let listener = listen(&socket(&dir)).unwrap();
        listener.set_nonblocking(false).unwrap();
        let server = std::thread::spawn(move || {
            for reply in [Ok(()), Err("no such thing".to_string())] {
                let (client, _) = listener.accept().unwrap();
                let stream = connection(client);
                assert_eq!(request_of(&stream).unwrap(), Request::View);
                let (read, write) = sysapi::fd::pipe().unwrap();
                drop(read);
                answer(&stream, &reply, Some(&write));
            }
        });
        assert!(ask(&dir, &Request::View).unwrap().is_some());
        assert_eq!(ask(&dir, &Request::View).unwrap_err(), Some("no such thing".into()));
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_keeper_is_no_answer() {
        let dir = folder("none");
        assert_eq!(ask(&dir, &Request::Stop).unwrap_err(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
