// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keeper (`hull keeper`, ADR 0635): the process that holds a
//! container's objects for its life, which `create` starts last and the
//! other commands ask over the `SOCK_SEQPACKET` socket `keeper` in the
//! state folder.
//!
//! It holds the view, the domain, the number space, user map, host name
//! and network space, and linuxd's endpoint, connection and root, in the
//! slots `assemble.rs` names, and the files of the IPC and cgroup
//! namespaces of the processes a bundle's paths name, as descriptors
//! `create` gives it, which each process it makes joins. It holds process
//! 1, which it makes and sets up but does not run until `start`. A
//! command asks it one request for each connection:
//!
//! - `first N ...`: it makes process 1, `config.json`'s `process` in the
//!   state folder, as it makes `exec`'s (below) but without running it,
//!   with the descriptors that come with the record as numbers N and on,
//!   and answers `ok LOCAL MACHINE`. `create` asks it, once: a process
//!   ends with the process that made it (radix-process(2)), and `create`
//!   ends before `start`;
//! - `start`: it looks for the program in the view and execs it in
//!   process 1, from `process.json` in the state folder;
//! - `exec {"process": P, "descriptors": [N, ...]}`: it starts P, a
//!   process as `config.json`'s `process` holds one, in the container,
//!   as process 1 was made, with `linux.seccomp`, the network and the
//!   host name of `config.json` in the state folder. The descriptors come
//!   with the record (SCM_RIGHTS), [`FDS_MAX`] at most, and the rest on
//!   `fds` records after it; the process has the first as number N, and
//!   so on. It answers `ok LOCAL MACHINE`, the process's number in the
//!   container and on the machine, and keeps the connection, on which it
//!   sends `exited STATUS`, the wait status, when the process ends. A
//!   process whose caller leaves first is killed: no one else can wait
//!   for it, as the keeper is its parent. A caller that sends `hangup`
//!   has every process of the session it leads hung up, and one that is
//!   marked to end with its terminal has what is left of that session hung
//!   up as it ends: when a terminal goes, the kernel hangs up its foreground
//!   process group alone, which a shell that waits for a program is not in,
//!   and a program in the background is not either;
//! - `signal N`: it sends signal N to process 1 (`kill`), which is its
//!   child, and which the person's session may not signal itself: a
//!   process may signal its own user's only in its session or domain, or
//!   below it (radix-posix(7));
//! - `kill N`: it sends signal N to every process of the domain but
//!   linuxd (`kill --all`);
//! - `stop`: it stops the domain, drops process 1 if it never ran, and
//!   ends (`delete`, and `kill` of a container that has not started);
//! - `update ...`: it sets the domain's limits, CPU time cap and CPU and
//!   node sets included (`update`);
//! - `connect {...}`, `disconnect NAME`, `publish {...}`, `unpublish {...}`:
//!   it gives its network space one more place, on a network, takes the
//!   place on a network away, and publishes a machine port to a port of
//!   the space, or stops (`hull network`, ADR 0638); a container that
//!   shares another process's space is refused, as that one's space is its
//!   to change;
//! - `pause`, `resume`, `frozen`: it freezes the domain, waiting up to
//!   [`FREEZE_TIME`] for every thread to wait, and thaws it back if one
//!   does not; it thaws the domain; it answers `ok yes` for a domain that
//!   is frozen and `ok no` for one that is not;
//! - `top`: it answers a record of JSON lines for each batch of the
//!   container's processes (`top::Record`), then a bare `ok`;
//! - `stats`: it answers `ok` and the domain's figures as JSON
//!   (`stats::Figures`), which `events --stats` prints as runc's line;
//! - `address`: it answers `ok` and where its space is on each segment as
//!   a JSON list, or `ok` alone for a container on the person's own
//!   network or on none, which `state` shows;
//! - `checkpoint {"options": O, "parent": P}`: it writes the container to
//!   the image folder that comes with the record, with `dump.log` and
//!   `stats-dump` in the work folder after it, and with `--parent-path`
//!   P the parent image's folder last (`checkpoint::save`). Unless O
//!   leaves it running, the container is stopped then and the keeper
//!   ends, as runc destroys a checkpointed container;
//! - `restore {"frozen": F, "parents": N, ...}`: in place of `first`, it
//!   makes the container again from the image folder that comes with the
//!   record (`checkpoint::restore`), with `restore.log` and
//!   `stats-restore` in the work folder after it, process 1's three
//!   standard descriptors, and the N parent images' folders, nearest
//!   first, and answers `ok LOCAL MACHINE` of process 1. With F the
//!   container stays frozen, its network sockets waiting for `resume`.
//!
//! It answers `ok`, or `error` and why, and answers only the person it
//! runs for (`socket_state`'s user). It starts linuxd again when it ends,
//! with `--again`, at most [`RESTARTS`] times a minute, and after that, or
//! when it cannot start, answers for it: `/proc` and `/sys` give ENOTCONN
//! and the calls linuxd took give ENOSYS (`linux::fallback`). When process 1
//! has ended it stops the domain, so that what process 1 left running
//! ends with it as a Linux namespace's processes end with its init, tells
//! each `exec` how its process ended, and ends itself. Its messages are in
//! `keeper.log` in the state folder.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use socket2::{Domain, Socket, Type};
use sysapi::net::FDS_MAX;

use super::checkpoint::image::{CHAIN_MAX, Options};
use super::config::Process;
use super::cpuset::Requested;
use super::network::{Join, Unpublish};
use super::plan::{CpuLimits, IoLimits, Limits, Publish};
use super::top::{self, Record};
use super::unix;
use crate::util;

/// The socket's name in the state folder.
pub const SOCKET: &str = "keeper";
/// The file `create` writes the program to start in.
pub const PROGRAM: &str = "process.json";
/// How many times linuxd is started again in a minute before the keeper
/// gives up on it.
pub const RESTARTS: usize = 5;
/// How long a command waits for the keeper's answer: `start` and `exec`
/// wait for an exec, which reads the program from the root filesystem.
const ANSWER_TIME: Duration = Duration::from_secs(30);
/// How long `checkpoint` and `restore` wait for theirs: the keeper writes
/// or reads the whole of the container's memory.
const IMAGE_TIME: Duration = Duration::from_secs(600);
/// How long the keeper waits for each record of a request.
const REQUEST_TIME: Duration = Duration::from_secs(5);
/// The longest record: one fills a sequenced packet socket's pipe, 64
/// KiB, at most. `exec`'s, with the process's environment, is the
/// longest.
pub const RECORD_MAX: usize = 65_536;
/// The record that brings more of `exec`'s descriptors.
const MORE_FDS: &[u8] = b"fds";
/// The record by which `exec`'s caller has its process hung up.
const HANG_UP: &[u8] = b"hangup";

/// How long `pause` waits for every thread of the domain to wait before it
/// thaws the domain again and fails, as runc's freezer does.
pub const FREEZE_TIME: Duration = Duration::from_secs(10);

/// How often `create` looks for the socket of the keeper it started.
const LISTEN_LOOK: Duration = Duration::from_millis(10);

/// What a command asks the keeper.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// Make process 1, with a descriptor for each number.
    First(Vec<u32>),
    Start,
    Exec(Box<ExecRequest>),
    /// Signal process 1.
    Signal(i32),
    /// Signal every process of the domain but linuxd.
    Kill(i32),
    Stop,
    Update(Limits),
    /// Put the container's network space on a segment.
    Connect(Join),
    /// Take it off the network of that name, and no other.
    Disconnect(String),
    /// Publish a machine port to one of the space's.
    Publish(Publish),
    /// Stop publishing a machine port.
    Unpublish(Unpublish),
    /// Where the space is on its segment.
    Address,
    /// The domain's figures.
    Stats,
    /// Freeze the domain.
    Pause,
    /// Thaw the domain.
    Resume,
    /// Whether the domain is frozen.
    Frozen,
    /// The container's processes.
    Top,
    /// Write the container to an image.
    Checkpoint(CheckpointRequest),
    /// Make the container again from an image, in place of `First`.
    Restore(RestoreRequest),
}

/// What `exec` asks the keeper to start: the process, and the number in
/// it of each descriptor that comes with the request, in the order they
/// come.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExecRequest {
    pub process: Process,
    pub descriptors: Vec<u32>,
    /// Whether it had the mark `exec::HANGS_UP`: its session ends with it.
    #[serde(default)]
    pub hangs_up: bool,
}

/// What `checkpoint` asks of the keeper. The image folder and the work
/// folder come with it, and the parent image's folder with `parent`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointRequest {
    pub options: Options,
    /// `--parent-path`, as given.
    pub parent: Option<String>,
}

/// What `restore` asks of the keeper. The image folder, the work folder
/// and process 1's three standard descriptors come with it, then the
/// folders of `parents` parent images, nearest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestoreRequest {
    /// `--frozen`.
    pub frozen: bool,
    /// `--tcp-established`.
    pub tcp_established: bool,
    /// `--file-locks`.
    pub file_locks: bool,
    pub parents: usize,
}

impl CheckpointRequest {
    /// How many folders come with it.
    fn folders(&self) -> usize {
        2 + usize::from(self.parent.is_some())
    }
}

impl RestoreRequest {
    /// How many descriptors come with it.
    fn descriptors(&self) -> usize {
        5 + self.parents
    }
}

impl Request {
    /// The request as the record that carries it.
    ///
    /// # Errors
    ///
    /// When `exec`'s process does not go into JSON.
    pub fn line(&self) -> serde_json::Result<String> {
        Ok(match self {
            Request::First(numbers) => {
                numbers.iter().fold("first".to_string(), |line, n| format!("{line} {n}"))
            }
            Request::Start => "start".into(),
            Request::Exec(exec) => format!("exec {}", serde_json::to_string(exec)?),
            Request::Signal(signal) => format!("signal {signal}"),
            Request::Kill(signal) => format!("kill {signal}"),
            Request::Stop => "stop".into(),
            Request::Update(limits) => format!("update {}", encode_limits(limits)),
            Request::Connect(join) => format!("connect {}", serde_json::to_string(join)?),
            Request::Disconnect(name) => format!("disconnect {name}"),
            Request::Publish(port) => format!("publish {}", serde_json::to_string(port)?),
            Request::Unpublish(port) => format!("unpublish {}", serde_json::to_string(port)?),
            Request::Address => "address".into(),
            Request::Stats => "stats".into(),
            Request::Pause => "pause".into(),
            Request::Resume => "resume".into(),
            Request::Frozen => "frozen".into(),
            Request::Top => "top".into(),
            Request::Checkpoint(asked) => format!("checkpoint {}", serde_json::to_string(asked)?),
            Request::Restore(asked) => format!("restore {}", serde_json::to_string(asked)?),
        })
    }

    /// The request a record carries.
    ///
    /// # Errors
    ///
    /// A record that is no request.
    pub fn parse(line: &str) -> Result<Request, String> {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match (word, rest) {
            ("first", numbers) => numbers
                .split_whitespace()
                .map(str::parse)
                .collect::<Result<_, _>>()
                .map(Request::First)
                .map_err(|_| format!("no descriptor numbers: {numbers}")),
            ("start", "") => Ok(Request::Start),
            ("exec", exec) => serde_json::from_str(exec)
                .map(Request::Exec)
                .map_err(|error| format!("no process to exec: {error}")),
            ("stop", "") => Ok(Request::Stop),
            ("signal", signal) => {
                signal.parse().map(Request::Signal).map_err(|_| format!("no signal: {signal}"))
            }
            ("kill", signal) => {
                signal.parse().map(Request::Kill).map_err(|_| format!("no signal: {signal}"))
            }
            ("update", limits) => decode_limits(limits).map(Request::Update),
            ("connect", join) => serde_json::from_str(join)
                .map(Request::Connect)
                .map_err(|error| format!("no network to join: {error}")),
            ("disconnect", name) if !name.is_empty() => Ok(Request::Disconnect(name.to_string())),
            ("publish", port) => serde_json::from_str(port)
                .map(Request::Publish)
                .map_err(|error| format!("no port to publish: {error}")),
            ("unpublish", port) => serde_json::from_str(port)
                .map(Request::Unpublish)
                .map_err(|error| format!("no port to stop publishing: {error}")),
            ("address", "") => Ok(Request::Address),
            ("stats", "") => Ok(Request::Stats),
            ("pause", "") => Ok(Request::Pause),
            ("resume", "") => Ok(Request::Resume),
            ("frozen", "") => Ok(Request::Frozen),
            ("top", "") => Ok(Request::Top),
            ("checkpoint", asked) => serde_json::from_str(asked)
                .map(Request::Checkpoint)
                .map_err(|error| format!("no checkpoint to write: {error}")),
            ("restore", asked) => match serde_json::from_str::<RestoreRequest>(asked) {
                Ok(restore) if restore.parents <= CHAIN_MAX => Ok(Request::Restore(restore)),
                Ok(restore) => Err(format!(
                    "a restore with {} parent images, where {CHAIN_MAX} is the most",
                    restore.parents
                )),
                Err(error) => Err(format!("no image to restore: {error}")),
            },
            _ => Err(format!("no request: {line}")),
        }
    }

    /// The request's first word, which the keeper's log names it by.
    fn word(&self) -> &'static str {
        match self {
            Request::First(_) => "first",
            Request::Start => "start",
            Request::Exec(_) => "exec",
            Request::Signal(_) => "signal",
            Request::Kill(_) => "kill",
            Request::Stop => "stop",
            Request::Update(_) => "update",
            Request::Connect(_) => "connect",
            Request::Disconnect(_) => "disconnect",
            Request::Publish(_) => "publish",
            Request::Unpublish(_) => "unpublish",
            Request::Address => "address",
            Request::Stats => "stats",
            Request::Pause => "pause",
            Request::Resume => "resume",
            Request::Frozen => "frozen",
            Request::Top => "top",
            Request::Checkpoint(_) => "checkpoint",
            Request::Restore(_) => "restore",
        }
    }
}

/// The limits `update` sets, as fourteen words: the CPU weight, the memory
/// limit in pages, the thread limit, the disk weight and the four rates,
/// the CPU quota, period and burst in nanoseconds, the idle class as 0 or
/// 1, and the CPU and memory node lists in Linux's list form, `-` for each
/// left as it is.
#[must_use]
pub fn encode_limits(limits: &Limits) -> String {
    let io = &limits.io;
    let cpu = &limits.cpu;
    let numbers = [
        limits.cpu_weight.map(u64::from),
        limits.memory_pages,
        limits.threads,
        io.weight.map(u64::from),
        io.read_bytes,
        io.write_bytes,
        io.read_ios,
        io.write_ios,
        cpu.quota_ns,
        cpu.period_ns,
        cpu.burst_ns,
        cpu.idle.map(u64::from),
    ];
    let lists =
        [&cpu.cpus, &cpu.mems].map(|asked| asked.as_ref().map(|asked| asked.list.to_string()));
    let words = numbers.map(|word| word.map(|n| n.to_string())).into_iter().chain(lists);
    words.map(|word| word.unwrap_or_else(|| "-".to_string())).collect::<Vec<_>>().join(" ")
}

/// The limits [`encode_limits`] wrote.
///
/// # Errors
///
/// Words that are not fourteen numbers, lists or `-`.
pub fn decode_limits(text: &str) -> Result<Limits, String> {
    let words: Vec<&str> = text.split(' ').collect();
    let [
        weight,
        pages,
        threads,
        io_weight,
        read_bytes,
        write_bytes,
        read_ios,
        write_ios,
        quota,
        period,
        burst,
        idle,
        cpus,
        mems,
    ] = words[..]
    else {
        return Err(format!("not fourteen limits: {text}"));
    };
    let number = |word: &str| match word {
        "-" => Ok(None),
        number => number.parse().map(Some).map_err(|_| format!("no limit: {number}")),
    };
    let narrow = |n: Option<u64>| n.map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    let list = |word: &str| match word {
        "-" => Ok(None),
        text => Requested::parse(text).map_err(|error| format!("no list: {error}")),
    };
    Ok(Limits {
        cpu_weight: narrow(number(weight)?),
        memory_pages: number(pages)?,
        threads: number(threads)?,
        cpu: CpuLimits {
            quota_ns: number(quota)?,
            period_ns: number(period)?,
            burst_ns: number(burst)?,
            idle: number(idle)?.map(|n| n != 0),
            cpus: list(cpus)?,
            mems: list(mems)?,
        },
        io: IoLimits {
            weight: narrow(number(io_weight)?),
            read_bytes: number(read_bytes)?,
            write_bytes: number(write_bytes)?,
            read_ios: number(read_ios)?,
            write_ios: number(write_ios)?,
        },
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

/// A connection to the keeper of the container in `dir`.
///
/// # Errors
///
/// `None` when no keeper listens, as it has ended with the container, or
/// `Some` of any other reason, which says nothing of the container.
fn connect(dir: &Path) -> Result<UnixStream, Option<String>> {
    let path = socket(dir);
    let connected = Socket::new(Domain::UNIX, Type::SEQPACKET, None)
        .and_then(|client| unix::connect(&client, &path).map(|()| connection(client)));
    connected.map_err(|error| match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => None,
        _ => Some(format!("{}: {}", path.display(), util::strip_os_error(&error))),
    })
}

/// The next record from the keeper, within [`ANSWER_TIME`]: what follows
/// `ok`.
///
/// # Errors
///
/// `None` when the keeper ended first, or `Some` of its refusal.
fn answer_of(stream: &UnixStream) -> Result<String, Option<String>> {
    answer_within(stream, ANSWER_TIME)
}

/// The next record from the keeper, within `time`.
///
/// # Errors
///
/// As [`answer_of`].
fn answer_within(stream: &UnixStream, time: Duration) -> Result<String, Option<String>> {
    match sysapi::poll::wait_readable(stream, time) {
        Ok(true) => {}
        Ok(false) => return Err(Some("the keeper did not answer".into())),
        Err(error) => return Err(Some(format!("the keeper's answer: {error}"))),
    }
    let mut record = vec![0u8; RECORD_MAX];
    let read = sysapi::net::receive_with_fds(stream.as_fd(), &mut record, &mut Vec::new(), 0)
        .map_err(|error| Some(format!("the keeper's answer: {error}")))?;
    let text = String::from_utf8_lossy(&record[..read]);
    match text.split_once(' ').unwrap_or((&text, "")) {
        ("ok", said) => Ok(said.to_string()),
        ("error", why) => Err(Some(why.to_string())),
        // It ended while answering.
        ("", _) => Err(None),
        _ => Err(Some(format!("the keeper answered {text:?}"))),
    }
}

/// Asks the keeper of the container in `dir`.
///
/// # Errors
///
/// `None` when no keeper answers (it has ended with the container), or
/// `Some` of the keeper's refusal, or of why it cannot be asked.
pub fn ask(dir: &Path, request: &Request) -> Result<(), Option<String>> {
    ask_for(dir, request).map(drop)
}

/// Asks the keeper of the container in `dir`, and returns what follows
/// its `ok`.
///
/// # Errors
///
/// As [`ask`].
pub fn ask_for(dir: &Path, request: &Request) -> Result<String, Option<String>> {
    let stream = connect(dir)?;
    let line = request.line().map_err(|error| Some(format!("asking the keeper: {error}")))?;
    sysapi::net::send_with_fds(&stream, line.as_bytes(), &[])
        .map_err(|error| Some(format!("asking the keeper: {error}")))?;
    answer_of(&stream)
}

/// Asks the keeper of the container in `dir` for its processes: the
/// records it sends in batches until a bare `ok`.
///
/// # Errors
///
/// `None` when no keeper answers (it has ended with the container), or
/// `Some` of the keeper's refusal.
pub fn processes(dir: &Path) -> Result<Vec<Record>, Option<String>> {
    let stream = connect(dir)?;
    let line = Request::Top.line().map_err(|error| Some(format!("asking the keeper: {error}")))?;
    sysapi::net::send_with_fds(&stream, line.as_bytes(), &[])
        .map_err(|error| Some(format!("asking the keeper: {error}")))?;
    let mut records = Vec::new();
    loop {
        let batch = answer_of(&stream)?;
        if batch.is_empty() {
            return Ok(records);
        }
        records.extend(top::records_of(&batch).map_err(Some)?);
    }
}

/// How many bytes of records a batch of the keeper's answer holds: a
/// record of the socket is [`RECORD_MAX`] long, with room for its `ok `.
pub const BATCH_BYTES: usize = RECORD_MAX - 16;

/// Asks the keeper of the container in `dir`, which `create` has just
/// started, to make process 1 with `fds`, one for each of `numbers`, the
/// descriptor numbers process 1 has them as: process 1's machine number.
/// It waits for the keeper's socket while `alive` says the keeper runs,
/// [`ANSWER_TIME`] at most.
///
/// # Errors
///
/// When the keeper did not start or refused, with why.
pub fn first(
    dir: &Path,
    numbers: &[u32],
    fds: &[BorrowedFd<'_>],
    alive: &dyn Fn() -> bool,
) -> Result<u64, String> {
    let request = Request::First(numbers.to_vec());
    let said = ask_new(dir, &request, fds, alive, ANSWER_TIME)
        .map_err(|why| why.unwrap_or_else(|| "the keeper ended making process 1".into()))?;
    machine_of(&said).ok_or_else(|| format!("the keeper answered ok {said:?}"))
}

/// Asks the keeper of the container in `dir`, which `restore` has just
/// started, to make the container again from the image whose folder is
/// the first of `fds`, as [`RestoreRequest`] lists them: process 1's
/// machine number.
///
/// # Errors
///
/// As [`first`].
pub fn restore(
    dir: &Path,
    request: RestoreRequest,
    fds: &[BorrowedFd<'_>],
    alive: &dyn Fn() -> bool,
) -> Result<u64, String> {
    let said = ask_new(dir, &Request::Restore(request), fds, alive, IMAGE_TIME)
        .map_err(|why| why.unwrap_or_else(|| "the keeper ended restoring the container".into()))?;
    machine_of(&said).ok_or_else(|| format!("the keeper answered ok {said:?}"))
}

/// Asks the keeper of the container in `dir` to write it to the image
/// folder that is the first of `fds`, as [`CheckpointRequest`] lists them.
///
/// # Errors
///
/// `None` when no keeper answers, or `Some` of why it did not.
pub fn checkpoint(
    dir: &Path,
    request: &CheckpointRequest,
    fds: &[BorrowedFd<'_>],
) -> Result<(), Option<String>> {
    let stream = connect(dir)?;
    let line = Request::Checkpoint(request.clone())
        .line()
        .map_err(|error| Some(format!("asking the keeper: {error}")))?;
    send_request(&stream, &line, fds)
        .map_err(|error| Some(format!("asking the keeper: {error}")))?;
    answer_within(&stream, IMAGE_TIME).map(drop)
}

/// Asks `request` with `fds` of the keeper of the container in `dir`,
/// which has just been started: it waits for the keeper's socket while
/// `alive` says the keeper runs, [`ANSWER_TIME`] at most, then `time`
/// for the answer.
///
/// # Errors
///
/// As [`ask`], and when the keeper did not start.
fn ask_new(
    dir: &Path,
    request: &Request,
    fds: &[BorrowedFd<'_>],
    alive: &dyn Fn() -> bool,
    time: Duration,
) -> Result<String, Option<String>> {
    let deadline = Instant::now() + ANSWER_TIME;
    let stream = loop {
        match connect(dir) {
            Ok(stream) => break stream,
            // It has not made its socket yet, or does not listen on it.
            Err(None) => {}
            Err(why) => return Err(why),
        }
        if !alive() {
            return Err(Some("the keeper ended as it started".into()));
        }
        if Instant::now() >= deadline {
            return Err(Some("the keeper did not start".into()));
        }
        std::thread::sleep(LISTEN_LOOK);
    };
    let line = request.line().map_err(|error| Some(error.to_string()))?;
    send_request(&stream, &line, fds)
        .map_err(|error| Some(format!("asking the keeper: {error}")))?;
    answer_within(&stream, time)
}

/// The machine number in the keeper's `LOCAL MACHINE`.
fn machine_of(said: &str) -> Option<u64> {
    said.split_once(' ')
        .filter(|(local, _)| local.parse::<u64>().is_ok())
        .and_then(|(_, machine)| machine.parse().ok())
}

/// A process the keeper started for `exec`, and the connection it says
/// the process's end on.
#[derive(Debug)]
pub struct Session {
    stream: UnixStream,
    /// Its machine number, which the person may signal. The keeper also
    /// says its number in the container's number space, which nothing
    /// outside the container needs.
    pub machine: u64,
    /// Whether the process had the mark `exec::HANGS_UP`.
    pub hangs_up: bool,
}

/// Asks the keeper of the container in `dir` to start `request`'s
/// process, with `fds`, one for each of its descriptors.
///
/// # Errors
///
/// `None` when no keeper answers, or `Some` of why the process did not
/// start: the keeper's refusal, such as a program not found in the
/// container, in runc's words.
pub fn exec(
    dir: &Path,
    request: &ExecRequest,
    fds: &[BorrowedFd<'_>],
) -> Result<Session, Option<String>> {
    let stream = connect(dir)?;
    send_exec(&stream, request, fds)
        .map_err(|error| Some(format!("asking the keeper: {error}")))?;
    let said = answer_of(&stream)?;
    let machine =
        machine_of(&said).ok_or_else(|| Some(format!("the keeper answered ok {said:?}")))?;
    Ok(Session { stream, machine, hangs_up: request.hangs_up })
}

/// Sends `exec`'s request and its descriptors.
fn send_exec(stream: &UnixStream, request: &ExecRequest, fds: &[BorrowedFd<'_>]) -> io::Result<()> {
    let line = Request::Exec(Box::new(request.clone())).line()?;
    send_request(stream, &line, fds)
}

/// Sends a request's record and its descriptors, [`FDS_MAX`] to a
/// record.
fn send_request(stream: &UnixStream, line: &str, fds: &[BorrowedFd<'_>]) -> io::Result<()> {
    if line.len() > RECORD_MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("the process takes {} bytes, and a request at most {RECORD_MAX}", line.len()),
        ));
    }
    let mut groups = fds.chunks(FDS_MAX);
    sysapi::net::send_with_fds(stream, line.as_bytes(), groups.next().unwrap_or_default())?;
    for group in groups {
        sysapi::net::send_with_fds(stream, MORE_FDS, group)?;
    }
    Ok(())
}

impl Session {
    /// Another hold of the session, for a process with the mark
    /// `exec::HANGS_UP`.
    pub fn marked(&self) -> Option<Session> {
        let stream = self.hangs_up.then(|| self.stream.try_clone().ok()).flatten()?;
        Some(Session { stream, machine: self.machine, hangs_up: true })
    }

    /// Has the keeper hang up the process and what it started.
    ///
    /// # Errors
    ///
    /// When the keeper has gone.
    pub fn hang_up(&self) -> io::Result<()> {
        sysapi::net::send_with_fds(&self.stream, HANG_UP, &[])
    }

    /// Waits for the process to end: its wait status.
    ///
    /// # Errors
    ///
    /// When the keeper ended without saying how the process did.
    pub fn wait(&self) -> io::Result<i32> {
        let mut record = [0u8; 64];
        let read = loop {
            let fds = &mut Vec::new();
            match sysapi::net::receive_with_fds(self.stream.as_fd(), &mut record, fds, 0) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                other => break other?,
            }
        };
        exit_status(&record[..read]).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the keeper ended without saying how the process did",
            )
        })
    }
}

impl AsFd for Session {
    /// The connection, which is readable once the process has ended.
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

/// The wait status an `exited STATUS` record gives.
fn exit_status(record: &[u8]) -> Option<i32> {
    std::str::from_utf8(record).ok()?.strip_prefix("exited ")?.parse().ok()
}

/// The keeper's listening socket at `path`, which takes the place of one
/// a keeper before it left.
fn listen(path: &Path) -> io::Result<Socket> {
    let _ = std::fs::remove_file(path);
    let listener = Socket::new(Domain::UNIX, Type::SEQPACKET, None)?;
    unix::bind(&listener, path)?;
    listener.listen(8)?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// Reads the next record of a request into `record`, within
/// [`REQUEST_TIME`], keeping its descriptors in `fds` until it holds
/// `keep`: how long it is.
fn receive(
    stream: &UnixStream,
    record: &mut [u8],
    fds: &mut Vec<OwnedFd>,
    keep: usize,
) -> Result<usize, String> {
    if !sysapi::poll::wait_readable(stream, REQUEST_TIME).map_err(|error| error.to_string())? {
        return Err("the request did not come".into());
    }
    sysapi::net::receive_with_fds(stream.as_fd(), record, fds, keep)
        .map_err(|error| error.to_string())
}

/// Reads one request from a connection, with the descriptors an `exec`
/// brings, one for each number it names.
fn request_of(stream: &UnixStream) -> Result<(Request, Vec<OwnedFd>), String> {
    let mut record = vec![0u8; RECORD_MAX];
    let mut fds = Vec::new();
    let read = receive(stream, &mut record, &mut fds, FDS_MAX)?;
    let request = Request::parse(String::from_utf8_lossy(&record[..read]).trim_end())?;
    let wanted = match &request {
        Request::First(numbers) => numbers.len(),
        Request::Exec(exec) => exec.descriptors.len(),
        Request::Checkpoint(checkpoint) => checkpoint.folders(),
        Request::Restore(restore) => restore.descriptors(),
        _ => 0,
    };
    fds.truncate(wanted);
    while fds.len() < wanted {
        let before = fds.len();
        let read = receive(stream, &mut record, &mut fds, wanted)?;
        if &record[..read] != MORE_FDS || fds.len() == before {
            let word = request.word();
            return Err(format!("the {word} named {wanted} descriptors and sent {before}"));
        }
    }
    Ok((request, fds))
}

/// Answers on a connection: `ok`, with what `exec` started, or `error`
/// and why.
fn answer(stream: &UnixStream, result: &Result<String, String>) {
    let line = match result {
        Ok(said) if said.is_empty() => "ok".to_string(),
        Ok(said) => format!("ok {said}"),
        Err(why) => format!("error {why}"),
    };
    // The asker may have gone; it has its answer or none.
    let _ = sysapi::net::send_with_fds(stream, line.as_bytes(), &[]);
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
    use std::collections::BTreeMap;
    use std::fs;
    use std::io;
    use std::net::{Ipv4Addr, SocketAddr};
    use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::ExitStatusExt;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use radix_abi::capability::{self, Rights};
    use radix_abi::{file, resource_domain, startup};
    use socket2::Socket;
    use sysapi::dir::Dir;
    use sysapi::kernel::new_descriptor;
    use sysapi::poll::{PollFd, poll};
    use sysapi::space::{Space, Udp};

    use super::{
        BATCH_BYTES, CheckpointRequest, ExecRequest, FREEZE_TIME, HANG_UP, PROGRAM, Request,
        Restarts, RestoreRequest, answer, connection, listen, request_of, socket,
    };
    use crate::hull::assemble::{
        self, Daemon, Joined, KEEPER_CGROUP, KEEPER_CONNECTION, KEEPER_CONTROL, KEEPER_ENDPOINT,
        KEEPER_FS_ROOT, KEEPER_IPC, KEEPER_LINUXD, KEEPER_LINUXD_ROOT, KEEPER_SHM, KEEPER_SPACE,
        KEEPER_VIEW, Kernel, Made, Program, Spaces,
    };
    use crate::hull::checkpoint::image::{self, Clocks, Folder, Image};
    use crate::hull::checkpoint::log::{self, Log};
    use crate::hull::checkpoint::restore::{self, Thawing};
    use crate::hull::checkpoint::{Keeping, save, stats as checkpoint_stats};
    use crate::hull::commands::{CONFIG, own_ids};
    use crate::hull::lease::{self, Change, Lessee, Resolv, Wire};
    use crate::hull::network::{self, Join, Unpublish};
    use crate::hull::plan::{self, Membership, Network, Publish};
    use crate::hull::seccomp;
    use crate::hull::state::NOT_RUNNING;
    use crate::hull::stats;
    use crate::hull::top;
    use crate::linux::fallback::Fallback;
    use crate::sys::{SYS, slot_of, status_name};
    use crate::util::{self, Fail, fail};

    /// How long the keeper waits between looks when nothing happens.
    const TICK: Duration = Duration::from_secs(1);
    /// Why a checkpoint or a restore cannot reach linuxd's state.
    const LINUXD_GONE: &str = "linuxd has ended and was not started again";
    /// Why they cannot once a request to linuxd failed.
    const LINUXD_UNREADABLE: &str = "an answer of linuxd's came late or cut short, and the keeper \
                                     cannot read linuxd's state again";
    /// How long the keeper, ending, waits for each `exec`'s process to
    /// end with the domain.
    const EXEC_END: Duration = Duration::from_secs(5);

    /// `config.json` in the state folder `dir`, as the person's ids read it.
    fn plan_in(dir: &Path) -> Result<plan::Plan, String> {
        let path = dir.join(CONFIG);
        let text = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        plan::from_json(&text, own_ids()).map_err(|error| error.to_string())
    }

    /// The container's `process.oomScoreAdj`, which linuxd shows, from
    /// `config.json` in the state folder `dir`: 0 without one.
    fn oom_score_adj(dir: &Path) -> i32 {
        plan_in(dir).ok().and_then(|plan| plan.process.oom_score_adj).unwrap_or(0)
    }

    /// The file of a namespace the container joined by path, which `create`
    /// gave the keeper as descriptor `n`: none for a namespace that the
    /// container does not join.
    fn held_file(n: u32, membership: Membership) -> Result<Option<OwnedFd>, Fail> {
        if !matches!(membership, Membership::Of(_)) {
            return Ok(None);
        }
        sysapi::fd::handed_down(n.cast_signed())
            .map(Some)
            .map_err(|error| fail(format!("descriptor {n}: {error}")))
    }

    /// What the keeper holds and watches.
    struct Keeper {
        kernel: Kernel,
        dir: PathBuf,
        daemon: Daemon,
        /// linuxd's number now, and the file that says it ended.
        linuxd: u64,
        linuxd_end: Option<OwnedFd>,
        /// The slot of the keeper's end of linuxd's control socket, which
        /// stays open for as long as the keeper runs, as linuxd ends the
        /// container when it closes; none once linuxd has ended and was
        /// not started again.
        control: Option<u32>,
        restarts: Restarts,
        /// Process 1, once `create` has asked for it, and once it runs
        /// the file that says it ended.
        first: Option<Made>,
        first_end: Option<OwnedFd>,
        started: bool,
        view: OwnedFd,
        /// The files of the IPC and cgroup namespaces of other processes
        /// that the container joins by path, which `create` gave it.
        ipc: Option<OwnedFd>,
        cgroup: Option<OwnedFd>,
        /// The container's own memory filesystem, with the bypass right,
        /// when it has an IPC namespace of its own.
        shm: Option<OwnedFd>,
        /// The processes `exec` started, which are the keeper's children.
        sessions: Vec<Session>,
        /// Whether someone asked for the container to be killed, or for a
        /// checkpoint that ended it: how process 1 ends says nothing then of
        /// the memory limit ([`stats::memory_end`]).
        kill_asked: bool,
        /// The DHCP clients of its places, once it has started in a
        /// network space of its own.
        leases: Option<Leases>,
        /// What a restore with `--frozen` left for `resume`.
        thawing: Option<Thawing>,
        /// The pre-dump since which the processes' spaces note the pages
        /// written ([`save::Request::noted_since`]).
        noted_since: Option<Clocks>,
        /// linuxd's connection, and what answers for linuxd once it is
        /// given up.
        fallback: Fallback,
        /// The other descriptors linuxd is started from, kept open.
        _held: Vec<OwnedFd>,
        done: bool,
    }

    /// The port a DHCP server listens on, and a client's.
    const DHCP_SERVER: u16 = 67;
    const DHCP_CLIENT: u16 = 68;
    /// The longest DHCP message a client takes: an Ethernet frame's
    /// payload, as netd's.
    const DHCP_MESSAGE_MAX: usize = 1500;

    /// A place's DHCP socket, made in the container's space.
    struct UdpWire(Udp);

    impl Wire for UdpWire {
        fn send(&mut self, to: Ipv4Addr, message: &[u8]) -> Result<(), String> {
            let sent = self.0.send_to(message, SocketAddr::from((to, DHCP_SERVER)));
            sent.map(drop).map_err(|error| error.to_string())
        }

        fn receive(&mut self) -> Option<Vec<u8>> {
            let mut buffer = [0; DHCP_MESSAGE_MAX];
            match sysapi::net::receive_now(&self.0, &mut buffer) {
                Ok(count) => Some(buffer[..count].to_vec()),
                Err(error) => {
                    if error.kind() != io::ErrorKind::WouldBlock {
                        eprintln!("hull keeper: reading a DHCP answer: {error}");
                    }
                    None
                }
            }
        }
    }

    /// The DHCP clients of the places of a container's own network space
    /// whose addresses a LAN's DHCP server gives (macvlan networks with
    /// `--ipam-driver dhcp`, ADR 0944), with what they need of the plan.
    ///
    /// Podman puts a running container on one more network through
    /// hull-network, which has no way to the keeper, so each turn looks at
    /// the space's places for one that waits for an address.
    struct Leases {
        /// The container's space, as sockets are made in it.
        space: Space,
        /// The file the container reads as /etc/resolv.conf, if any.
        resolv: Option<Resolv>,
        /// The host name the clients give the servers.
        host_name: String,
        clients: Vec<Lessee<UdpWire>>,
        /// The DNS servers of the leases that resolv.conf holds.
        servers: Vec<Ipv4Addr>,
        /// The places whose client could not be started, which are not
        /// tried again: the failure is in the log once.
        refused: Vec<u32>,
    }

    impl Leases {
        /// The clients of the container `id` with `plan`, none yet; nothing
        /// for a container on the person's own network or in another
        /// process's space, whose places are not its own.
        ///
        /// # Errors
        ///
        /// A capability to the space that cannot be had for its sockets.
        fn of(plan: &plan::Plan, id: &str) -> Result<Option<Leases>, String> {
            if network::changeable(&plan.network).is_err() {
                return Ok(None);
            }
            // The space is in a slot of the keeper's own, which is no
            // descriptor; its sockets are made through a copy that is one.
            let space =
                new_descriptor(|to| capability::derive(&SYS, KEEPER_SPACE, to, Rights::ALL, 0))
                    .map_err(|status| {
                        format!("the container's network space: {}", status_name(status.0))
                    })?;
            let resolv = plan
                .mounts
                .iter()
                .find(|mount| mount.destination == "/etc/resolv.conf")
                .map(|mount| Resolv::open(Path::new(&mount.source)));
            // Podman names a container with no host name of its own by
            // its short ID.
            let host_name = plan.hostname.clone().unwrap_or_else(|| id.chars().take(12).collect());
            Ok(Some(Leases {
                space: Space::new(space),
                resolv,
                host_name,
                clients: Vec::new(),
                servers: Vec::new(),
                refused: Vec::new(),
            }))
        }

        /// Starts a client for each place of a DHCP segment that has no
        /// address and no client, and drops those of places that are gone.
        /// With `wait`, as the container starts, the new clients have
        /// [`lease::FIRST_LEASE`] to get their first leases.
        ///
        /// # Errors
        ///
        /// The places that cannot be read, and with `wait` a socket that
        /// cannot be made or a lease that does not come.
        fn adopt(&mut self, kernel: &mut Kernel, wait: bool) -> Result<(), String> {
            let links = kernel.places(KEEPER_SPACE)?;
            let there = |index: u32| links.iter().any(|link| link.index == index);
            let held = self.clients.len();
            self.clients.retain(|client| there(client.index));
            self.refused.retain(|&index| there(index));
            let first = self.clients.len();
            // A place on a macvlan segment is without an address only on a
            // segment whose addresses come by DHCP, until a lease.
            let waiting = links.iter().filter(|link| link.macvlan && link.v4.is_none());
            for link in waiting {
                let index = link.index;
                if self.refused.contains(&index) || self.clients.iter().any(|c| c.index == index) {
                    continue;
                }
                let local = SocketAddr::from((Ipv4Addr::UNSPECIFIED, DHCP_CLIENT));
                match self.space.udp_on_link(index, local) {
                    Ok(udp) => {
                        let wire = UdpWire(udp);
                        let client =
                            Lessee::new(link, wire, &self.host_name, seed(), Instant::now());
                        self.clients.push(client);
                    }
                    Err(error) => {
                        let why = format!("the DHCP socket of {}: {error}", link.name);
                        if wait {
                            self.clients.truncate(first);
                            return Err(why);
                        }
                        eprintln!("hull keeper: {why}");
                        self.refused.push(index);
                    }
                }
            }
            if wait && self.clients.len() > first {
                let indexes: Vec<u32> = self.clients[first..].iter().map(|c| c.index).collect();
                let got = lease::first_leases(
                    &mut self.clients[first..],
                    &mut Instant::now,
                    &mut || std::thread::sleep(Duration::from_millis(50)),
                    &mut |number, change| set_address(kernel, indexes[number], change),
                );
                if let Err(why) = got {
                    // The leases some of them have go back with them.
                    let now = Instant::now();
                    for client in &mut self.clients[first..] {
                        for change in client.release(now) {
                            report(set_address(kernel, client.index, &change), &client.interface);
                        }
                    }
                    self.clients.truncate(first);
                    return Err(why);
                }
            }
            if wait || first != held {
                self.write_servers();
            }
            Ok(())
        }

        /// What each client has to do now: the messages that came and its
        /// timers, and the addresses and resolv.conf that follow.
        fn turn(&mut self, kernel: &mut Kernel) {
            if let Err(why) = self.adopt(kernel, false) {
                eprintln!("hull keeper: looking for places that take DHCP: {why}");
            }
            let now = Instant::now();
            let mut changed = false;
            for client in &mut self.clients {
                for change in client.poll(now) {
                    changed = true;
                    report(set_address(kernel, client.index, &change), &client.interface);
                }
            }
            if changed {
                self.write_servers();
            }
        }

        /// Gives back the leases of the places on `segment`, or of every
        /// place for none, and drops their clients.
        fn release(&mut self, segment: Option<&str>) {
            let now = Instant::now();
            let picked = |client: &Lessee<UdpWire>| segment.is_none_or(|s| client.segment == s);
            for client in self.clients.iter_mut().filter(|client| picked(client)) {
                // The place is left next, or ends with the container: the
                // address it keeps until then is of no matter.
                let _ = client.release(now);
            }
            self.clients.retain(|client| !picked(client));
            self.write_servers();
        }

        /// Puts the DNS servers of the leases in resolv.conf in place of
        /// those it had put there, when they have changed. It is called
        /// when a lease or a client changes, so that a file that cannot be
        /// written is said once for each change.
        fn write_servers(&mut self) {
            let mut servers: Vec<Ipv4Addr> = Vec::new();
            for server in self.clients.iter().flat_map(Lessee::servers) {
                if !servers.contains(server) {
                    servers.push(*server);
                }
            }
            if servers == self.servers {
                return;
            }
            let Some(resolv) = &mut self.resolv else { return };
            match resolv.replace(&self.servers, &servers) {
                Ok(()) => self.servers = servers,
                Err(why) => eprintln!("hull keeper: {why}"),
            }
        }

        /// The sockets each turn waits on.
        fn sockets(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
            self.clients.iter().map(|client| client.wire().0.as_fd())
        }

        /// How long until a client has something to do without a message.
        fn wait(&self, now: Instant) -> Option<Duration> {
            self.clients.iter().map(|client| client.next().saturating_duration_since(now)).min()
        }
    }

    /// A number from the kernel's random source, else from the clock, for
    /// a client's transaction numbers and waits, as netd's.
    fn seed() -> u64 {
        sysapi::random::bytes::<8>().map_or_else(|_| util::now_ns(), u64::from_ne_bytes)
    }

    /// Says on the keeper's log what the kernel refused of a lease of the
    /// place `interface`: the client goes on, and asks again in its time.
    fn report(result: Result<(), String>, interface: &str) {
        if let Err(why) = result {
            eprintln!("hull keeper: {interface}: {why}");
        }
    }

    /// Hangs up the process `exec` started as `pid`, and the others of the
    /// session it leads on its terminal: SIGHUP, and SIGCONT for one that is
    /// stopped, as the kernel sends both when a session's terminal goes.
    fn hang_up(pid: u64) {
        eprintln!("hull keeper: hanging up the session of exec's {pid}");
        let processes = Kernel::domain_statuses(startup::SLOT_DOMAIN).unwrap_or_else(|why| {
            eprintln!("hull keeper: the session of {pid}: {why}");
            Vec::new()
        });
        for number in top::session_of(&processes, pid) {
            let Ok(number) = libc::pid_t::try_from(number) else { continue };
            for signal in [libc::SIGHUP, libc::SIGCONT] {
                // One may have ended since the list was read.
                let _ = sysapi::process::kill(number, signal);
            }
        }
    }

    /// A process `exec` started, and the caller that waits for it.
    struct Session {
        /// The caller's connection, until it hangs up.
        caller: Option<UnixStream>,
        /// The process's machine number.
        pid: u64,
        /// Readable once it has ended; none when the process had ended
        /// before it could be had, which each turn then looks for.
        end: Option<OwnedFd>,
        /// Whether what is left of its session is hung up as it ends.
        hangs_up: bool,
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
        // `run` blocks the signals it passes on before it makes the keeper,
        // and the container's processes start with the keeper's mask.
        sysapi::signal::unblock_all().map_err(|error| fail(format!("its signals: {error}")))?;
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
            oom_score_adj: oom_score_adj(dir),
        };
        let view = fds.remove(2);
        let fallback = Fallback::new(fds.remove(0));
        // Which files `create` gave it: a container whose plan cannot be
        // read is not started without the namespaces it joins.
        let namespaces = plan_in(dir).map_err(fail)?.namespaces;
        let ipc = held_file(KEEPER_IPC, namespaces.ipc)?;
        let cgroup = held_file(KEEPER_CGROUP, namespaces.cgroup)?;
        let shm = match namespaces.ipc {
            Membership::New => Some(
                sysapi::fd::handed_down(KEEPER_SHM.cast_signed())
                    .map_err(|error| fail(format!("descriptor {KEEPER_SHM}: {error}")))?,
            ),
            Membership::Maker | Membership::Of(_) => None,
        };
        let control = sysapi::fd::handed_down(KEEPER_CONTROL.cast_signed())
            .map_err(|error| fail(format!("descriptor {KEEPER_CONTROL}: {error}")))?;
        let mut kernel = Kernel::new();
        let control = Some(kernel.hold(control));
        let path = socket(dir);
        let listener =
            listen(&path).map_err(|error| fail(format!("{}: {error}", path.display())))?;
        let mut keeper = Keeper {
            kernel,
            dir: dir.to_path_buf(),
            daemon,
            linuxd,
            linuxd_end: Kernel::process_file(linuxd).ok(),
            control,
            restarts: Restarts::default(),
            first: None,
            first_end: None,
            started: false,
            view,
            ipc,
            cgroup,
            shm,
            sessions: Vec::new(),
            kill_asked: false,
            leases: None,
            thawing: None,
            noted_since: None,
            fallback,
            _held: fds,
            done: false,
        };
        eprintln!("hull keeper: holding the container; linuxd is {linuxd}");
        while !keeper.done {
            keeper.turn(&listener);
        }
        // Before the keeper ends: process 1 is the monitor's to reap only
        // once it has.
        keeper.note_memory_end();
        let _ = fs::remove_file(&path);
        if let Some(leases) = &mut keeper.leases {
            leases.release(None);
        }
        keeper.end_sessions();
        eprintln!("hull keeper: done");
        Ok(0)
    }

    impl Keeper {
        /// Waits for a request or an end, and acts on it.
        fn turn(&mut self, listener: &Socket) {
            let mut fds = vec![
                PollFd::new(listener.as_fd(), libc::POLLIN),
                PollFd::optional(self.first_end.as_ref().map(AsFd::as_fd), libc::POLLIN),
                PollFd::optional(self.linuxd_end.as_ref().map(AsFd::as_fd), libc::POLLIN),
            ];
            for session in &self.sessions {
                fds.push(PollFd::optional(session.end.as_ref().map(AsFd::as_fd), libc::POLLIN));
                let caller = session.caller.as_ref().map(AsFd::as_fd);
                fds.push(PollFd::optional(caller, libc::POLLIN));
            }
            let mut wait = TICK;
            if let Some(leases) = &self.leases {
                fds.extend(leases.sockets().map(|fd| PollFd::new(fd, libc::POLLIN)));
                // A client that is due is served at once, but never in a
                // loop that has not let the clock move.
                let due = leases.wait(Instant::now()).unwrap_or(TICK);
                wait = due.clamp(Duration::from_millis(10), TICK);
            }
            if poll(&mut fds, Some(wait)).is_err() {
                return;
            }
            let ready: Vec<bool> = fds.iter().map(|fd| fd.revents() != 0).collect();
            drop(fds);
            if let Some(leases) = &mut self.leases {
                leases.turn(&mut self.kernel);
            }
            if ready[1] {
                eprintln!("hull keeper: process 1 has ended; stopping what is left of it");
                let _ = resource_domain::stop(&SYS, startup::SLOT_DOMAIN);
                self.done = true;
                return;
            }
            if ready[2] {
                self.linuxd_ended();
            }
            // From the last, as a session that ends moves those after it.
            for (index, pair) in ready[3..3 + 2 * self.sessions.len()].chunks(2).enumerate().rev() {
                let session = &mut self.sessions[index];
                if pair[1] && session.caller_hangs_up() {
                    hang_up(session.pid);
                }
                if pair[0] || session.end.is_none() {
                    // Before it is waited for, while its number is its own.
                    if session.hangs_up {
                        hang_up(session.pid);
                    }
                    if session.ended() {
                        self.sessions.remove(index);
                    }
                }
            }
            if ready[0] {
                while let Ok((client, _)) = listener.accept() {
                    self.serve(connection(client));
                    if self.done {
                        break;
                    }
                }
            }
        }

        /// linuxd ended: it is started again unless it has too often. One
        /// that is not is given up for the container's life.
        fn linuxd_ended(&mut self) {
            self.linuxd_end = None;
            if let Some(control) = self.control.take() {
                self.kernel.close(control);
            }
            // The linuxd a keeper started is its child, to be waited for.
            if let Ok(pid) = libc::pid_t::try_from(self.linuxd) {
                let _ = sysapi::process::try_wait(pid);
            }
            if !self.restarts.allow(Instant::now()) {
                eprintln!(
                    "hull keeper: linuxd ended {} times in a minute; the container goes on \
                     without it, and what it asks of linuxd fails",
                    super::RESTARTS + 1
                );
                self.fallback.give_up(KEEPER_ENDPOINT);
                return;
            }
            match assemble::start_linuxd(&mut self.kernel, &self.daemon, true) {
                Ok(started) => {
                    let number = started.number;
                    eprintln!("hull keeper: linuxd ended; started it again as {number}");
                    self.linuxd = number;
                    self.linuxd_end = Kernel::process_file(number).ok();
                    self.control = Some(started.control);
                }
                Err(why) => {
                    eprintln!("hull keeper: linuxd ended, and starting it again: {why}");
                    self.fallback.give_up(KEEPER_ENDPOINT);
                }
            }
        }

        /// Answers one connection, which an `exec` keeps.
        fn serve(&mut self, stream: UnixStream) {
            let _ = stream.set_nonblocking(false);
            let own = sysapi::process::uid();
            let peer = file::socket_state(&SYS, sysapi::kernel::slot_of(&stream));
            if !peer.is_ok_and(|state| state.user == own) {
                let refused = Err("the keeper answers its container's owner alone".into());
                return answer(&stream, &refused);
            }
            let (request, fds) = match request_of(&stream) {
                Ok(read) => read,
                Err(why) => return answer(&stream, &Err(why)),
            };
            let result = match request {
                Request::First(ref numbers) => self
                    .make_first(numbers, fds)
                    .map(|made| format!("{} {}", made.local, made.machine)),
                Request::Start => self.start().map(|()| String::new()),
                Request::Exec(ref exec) => match self.exec(exec, fds) {
                    Ok((local, mut session)) => {
                        answer(&stream, &Ok(format!("{local} {}", session.pid)));
                        session.caller = Some(stream);
                        self.sessions.push(session);
                        return;
                    }
                    Err(why) => Err(why),
                },
                Request::Stop => self.stop().map(|()| String::new()),
                // Process 1 has not run, so nothing takes the signal.
                Request::Signal(_) | Request::Kill(_) if !self.started => {
                    self.stop().map(|()| String::new())
                }
                Request::Signal(signal) => {
                    self.kill_asked |= signal == libc::SIGKILL;
                    self.signal_first(signal).map(|()| String::new())
                }
                Request::Kill(signal) => {
                    self.kill_asked |= signal == libc::SIGKILL;
                    self.kill_all(signal).map(|()| String::new())
                }
                Request::Update(ref limits) => {
                    assemble::update(&mut self.kernel, startup::SLOT_DOMAIN, limits)
                        .map(|()| String::new())
                }
                Request::Connect(ref join) => self.connect(join).map(|()| String::new()),
                Request::Disconnect(ref name) => self.disconnect(name).map(|()| String::new()),
                Request::Publish(ref port) => self.publish(port).map(|()| String::new()),
                Request::Unpublish(port) => self.unpublish(port).map(|()| String::new()),
                Request::Address => self.address(),
                Request::Stats => self.stats(),
                Request::Pause => Keeper::pause().map(|()| String::new()),
                Request::Resume => self.resume().map(|()| String::new()),
                Request::Frozen => Keeper::frozen(),
                Request::Top => return self.top(&stream),
                Request::Checkpoint(ref asked) => {
                    self.checkpoint(asked, fds).map(|()| String::new())
                }
                Request::Restore(asked) => {
                    self.restore(asked, fds).map(|made| format!("{} {}", made.local, made.machine))
                }
            };
            if let Err(why) = &result {
                eprintln!("hull keeper: {}: {why}", request.word());
            }
            answer(&stream, &result);
        }

        /// `config.json` in the state folder, as the person's ids read it.
        fn plan(&self) -> Result<plan::Plan, String> {
            plan_in(&self.dir)
        }

        /// What each process of the container is put in, for `plan`.
        fn joined(&self, plan: &plan::Plan) -> Joined {
            Joined {
                domain: startup::SLOT_DOMAIN,
                view: sysapi::kernel::slot_of(&self.view),
                numbers: startup::SLOT_NUMBERS,
                users: startup::SLOT_USERS,
                host: (plan.namespaces.uts != Membership::Maker).then_some(startup::SLOT_HOST),
                network: (plan.network != Network::Host).then_some(KEEPER_SPACE),
                ipc: self.ipc.as_ref().map(sysapi::kernel::slot_of),
                cgroup: self.cgroup.as_ref().map(sysapi::kernel::slot_of),
                endpoint: KEEPER_ENDPOINT,
            }
        }

        /// The slot of the network space the container's own `network`
        /// namespace is, which `connect`, `publish` and the like change.
        ///
        /// # Errors
        ///
        /// For a container on the person's own network, which has no
        /// space to change, or in the space of another process, which is
        /// that one's to change ([`network::changeable`]).
        fn own_space(&self) -> Result<u32, String> {
            network::changeable(&self.plan()?.network).map(|()| KEEPER_SPACE)
        }

        /// Puts the container's space on the network `join` names.
        fn connect(&mut self, join: &Join) -> Result<(), String> {
            let space = self.own_space()?;
            let id = self.id();
            assemble::connect(&mut self.kernel, space, &id, join)
        }

        /// Takes the container's space off the network `name`, with the
        /// lease of its place there given back first.
        fn disconnect(&mut self, name: &str) -> Result<(), String> {
            let space = self.own_space()?;
            if let Some(leases) = &mut self.leases {
                leases.release(Some(name));
            }
            let id = self.id();
            assemble::disconnect(&mut self.kernel, space, &id, name)
        }

        /// The container's ID: its state folder's name.
        fn id(&self) -> String {
            self.dir
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
        }

        /// Publishes the machine's port `port.host` to the container's.
        fn publish(&mut self, port: &Publish) -> Result<(), String> {
            let space = self.own_space()?;
            self.kernel.publish(space, port)
        }

        /// Stops publishing the machine's port.
        fn unpublish(&mut self, port: Unpublish) -> Result<(), String> {
            let space = self.own_space()?;
            self.kernel.unpublish(space, port.protocol, port.host, port.address)
        }

        /// Where the container's space is on each of its segments, as a
        /// JSON list, or nothing for a container with no space or on no
        /// segment.
        fn address(&mut self) -> Result<String, String> {
            if self.plan()?.network == Network::Host {
                return Ok(String::new());
            }
            let places: Vec<network::Place> = self
                .kernel
                .places(KEEPER_SPACE)?
                .into_iter()
                .map(|link| network::Place { segment: link.segment, ipv4: link.v4, ipv6: link.v6 })
                .collect();
            if places.is_empty() {
                return Ok(String::new());
            }
            serde_json::to_string(&places).map_err(|error| error.to_string())
        }

        /// The domain's figures as JSON.
        fn stats(&mut self) -> Result<String, String> {
            let mut figures = Kernel::domain_figures(startup::SLOT_DOMAIN)?;
            if self.plan()?.network != Network::Host {
                figures.interfaces = stats::interfaces(&self.kernel.places(KEEPER_SPACE)?);
            }
            serde_json::to_string(&figures).map_err(|error| error.to_string())
        }

        /// Freezes the domain, and thaws it again if a thread of it does
        /// not wait within [`FREEZE_TIME`], as runc's freezer does.
        fn pause() -> Result<(), String> {
            let wait_ns = u64::try_from(FREEZE_TIME.as_nanos()).unwrap_or(u64::MAX);
            let all_held = resource_domain::set_frozen(&SYS, startup::SLOT_DOMAIN, true, wait_ns)
                .map_err(|status| format!("freezing: {}", status_name(status.0)))?
                .all_held;
            if all_held {
                return Ok(());
            }
            // A thaw that fails leaves nothing more to say than the freeze did.
            let _ = resource_domain::set_frozen(&SYS, startup::SLOT_DOMAIN, false, 0);
            Err(format!(
                "could not freeze the container's processes within {} s",
                FREEZE_TIME.as_secs()
            ))
        }

        /// The keeper's calls of a checkpoint and a restore, on what it
        /// holds of the container.
        fn keeping(&mut self) -> Keeping<'_> {
            Keeping {
                kernel: &mut self.kernel,
                view: self.view.as_fd(),
                shm: self.shm.as_ref().map(AsFd::as_fd),
            }
        }

        /// Thaws the domain: after a restore with `--frozen`, once the
        /// network sockets are made and the space may speak, and its DHCP
        /// clients have started.
        fn resume(&mut self) -> Result<(), String> {
            if let Some(thawing) = self.thawing.take() {
                let mut calls = self.keeping();
                if let Err(why) = thawing.finish(&mut calls) {
                    // What was made of it cannot go on: it ends as a
                    // restore that failed does.
                    return Err(self
                        .stop()
                        .err()
                        .map_or(why.clone(), |more| format!("{why}; {more}")));
                }
                let leases = Leases::of(&self.plan()?, &self.id())?;
                self.leases = leases;
                if let Some(leases) = &mut self.leases {
                    leases.adopt(&mut self.kernel, false)?;
                }
            }
            resource_domain::set_frozen(&SYS, startup::SLOT_DOMAIN, false, 0)
                .map(drop)
                .map_err(|status| format!("thawing: {}", status_name(status.0)))
        }

        /// The slot of linuxd's control socket for a checkpoint or a
        /// restore, or why linuxd's state cannot be read.
        fn control(&self) -> Result<u32, &'static str> {
            match self.control {
                None => Err(LINUXD_GONE),
                Some(control) if self.kernel.control_failed(control) => Err(LINUXD_UNREADABLE),
                Some(control) => Ok(control),
            }
        }

        /// Closes the keeper's slots of restored processes.
        fn let_go(&mut self, others: &BTreeMap<u32, u32>) {
            for &slot in others.values() {
                self.kernel.close(slot);
            }
        }

        /// Writes the container to the folders `fds` brings, as `asked`
        /// says: the image's, the work folder, and the parent image's with
        /// `--parent-path`. A checkpoint that stops the container ends
        /// the keeper.
        fn checkpoint(
            &mut self,
            asked: &CheckpointRequest,
            fds: Vec<OwnedFd>,
        ) -> Result<(), String> {
            let first = self.first.filter(|_| self.started).ok_or(NOT_RUNNING)?;
            if self.thawing.is_some() {
                return Err("the container was restored with --frozen: resume it first".into());
            }
            let plan = self.plan()?;
            let mut folders = fds.into_iter().map(Dir::from);
            let (Some(image), Some(work)) = (folders.next(), folders.next()) else {
                return Err("the image and work folders did not come".into());
            };
            let parent = match (&asked.parent, folders.next()) {
                (Some(path), Some(dir)) => {
                    let read =
                        Image::read(&dir).map_err(|why| format!("--parent-path {path}: {why}"))?;
                    Some((path.as_str(), read))
                }
                (None, None) => None,
                _ => return Err("the parent image's folder did not come".into()),
            };
            let id = self.id();
            let exec: Vec<u64> = self.sessions.iter().map(|session| session.pid).collect();
            let request = save::Request {
                id: &id,
                options: asked.options,
                parent: parent.as_ref().map(|(path, read)| (*path, read)),
                // None again if this checkpoint fails.
                noted_since: self.noted_since.take(),
                first: (first.slot, first.machine),
                exec: &exec,
                own_space: network::changeable(&plan.network).is_ok(),
                in_space: plan.network != Network::Host,
                namespaces: plan.namespaces,
                linuxd: self.control()?,
            };
            let mut calls = self.keeping();
            let done =
                save::checkpoint(&mut calls, &request, &Folder::new(image), &Folder::new(work))?;
            self.noted_since = done.noted_since;
            if done.stopped {
                eprintln!("hull keeper: checkpointed the container, and stopped it");
                self.kill_asked = true;
                self.done = true;
            } else {
                eprintln!("hull keeper: checkpointed the container, which goes on");
            }
            Ok(())
        }

        /// Makes the container again, in place of `first`, from the image
        /// `fds` brings with the work folder, process 1's standard
        /// descriptors and the parent images' folders: process 1.
        fn restore(&mut self, asked: RestoreRequest, fds: Vec<OwnedFd>) -> Result<Made, String> {
            if self.first.is_some() {
                return Err("process 1 has been made already".into());
            }
            let plan = self.plan()?;
            let filter = seccomp::filter(plan.seccomp.as_ref(), plan.process.no_new_privileges)?;
            let mut fds = fds.into_iter();
            let mut next = || fds.next().ok_or("the restore's descriptors did not come");
            let folder = Dir::from(next()?);
            let work = Folder::new(Dir::from(next()?));
            let stdio = [next()?, next()?, next()?];
            let mut folders = vec![folder];
            folders.extend(fds.map(Dir::from));
            let mut log = Log::to(work.create(log::RESTORE)?);
            let (image, parents) = read_chain(&folders).inspect_err(|why| log.line(why))?;
            let own_space = network::changeable(&plan.network).is_ok();
            if !asked.frozen {
                // The places' addresses come before the sockets bound to
                // them.
                self.leases = Leases::of(&plan, &self.id())?;
                if let Some(leases) = &mut self.leases {
                    leases.adopt(&mut self.kernel, true)?;
                }
            }
            let joined = self.joined(&plan);
            let request = restore::Request {
                image: &image,
                folders: &folders,
                parents: &parents,
                joined: &joined,
                process: &plan.process,
                id_maps: &plan.id_maps,
                base_filter: filter.as_ref().map_or(&[], |filter| &filter.program),
                sysctl: &plan.sysctl,
                keeper: startup::SLOT_PROCESS,
                stdio: stdio.each_ref().map(sysapi::kernel::slot_of),
                frozen: asked.frozen,
                own_space,
                namespaces: plan.namespaces,
                tcp_established: asked.tcp_established,
                file_locks: asked.file_locks,
                linuxd: self.control()?,
                linuxd_root: self.daemon.fs_root,
            };
            let mut calls = self.keeping();
            let restored = restore::restore(&mut calls, &request, &mut log)?;
            // The processes hold their own.
            drop(stdio);
            if let Err(why) = work.write(checkpoint_stats::RESTORE, &restored.stats.bytes()) {
                eprintln!("hull keeper: restore: {why}");
            }
            let first = restored.first;
            self.first = Some(first);
            self.started = true;
            self.first_end = Kernel::process_file(first.machine).ok();
            let thawing = Thawing {
                deferred: restored.deferred,
                others: restored.others,
                quiet: asked.frozen && own_space,
            };
            if asked.frozen {
                self.thawing = Some(thawing);
            } else {
                self.let_go(&thawing.others);
            }
            eprintln!(
                "hull keeper: restored the container; process 1 is {}{}",
                first.machine,
                if asked.frozen { ", frozen" } else { "" }
            );
            Ok(first)
        }

        /// `yes` when a freeze applies to the domain, else `no`.
        fn frozen() -> Result<String, String> {
            let now = resource_domain::freezing(&SYS, startup::SLOT_DOMAIN)
                .map_err(|status| format!("its freezer: {}", status_name(status.0)))?;
            Ok(if now.effective { "yes" } else { "no" }.into())
        }

        /// Answers `top`: the records of the container's processes in batches
        /// of at most [`BATCH_BYTES`], then a bare `ok`.
        fn top(&self, stream: &UnixStream) {
            let records =
                Kernel::domain_records(startup::SLOT_DOMAIN, startup::SLOT_NUMBERS, self.linuxd);
            match records {
                Err(why) => {
                    eprintln!("hull keeper: top: {why}");
                    answer(stream, &Err(why));
                }
                Ok(records) => {
                    for batch in top::batches(&records, BATCH_BYTES) {
                        answer(stream, &Ok(batch));
                    }
                    answer(stream, &Ok(String::new()));
                }
            }
        }

        /// Makes process 1, `config.json`'s process, with `fds` as its
        /// descriptors `numbers`, and holds it without running it.
        fn make_first(&mut self, numbers: &[u32], fds: Vec<OwnedFd>) -> Result<Made, String> {
            if self.first.is_some() {
                return Err("process 1 has been made already".into());
            }
            let plan = self.plan()?;
            let filter = seccomp::filter(plan.seccomp.as_ref(), plan.process.no_new_privileges)?;
            let descriptors: Vec<(u32, u32)> =
                fds.iter().map(sysapi::kernel::slot_of).zip(numbers.iter().copied()).collect();
            let joined = self.joined(&plan);
            let made = assemble::make_process(
                &mut self.kernel,
                &joined,
                &plan.process,
                filter.as_ref(),
                &descriptors,
            )?;
            // Process 1 holds its own.
            drop(fds);
            eprintln!("hull keeper: made process 1 as {} ({})", made.local, made.machine);
            self.first = Some(made);
            Ok(made)
        }

        /// Execs the container's program in process 1.
        fn start(&mut self) -> Result<(), String> {
            if self.started {
                return Err("the container has started already".into());
            }
            let first = self.first.ok_or("process 1 has not been made")?;
            // A container's network is up before its program runs.
            let mut leases = Leases::of(&self.plan()?, &self.id())?;
            if let Some(leases) = &mut leases {
                leases.adopt(&mut self.kernel, true)?;
            }
            self.leases = leases;
            let path = self.dir.join(PROGRAM);
            let text = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            let program: Program = serde_json::from_slice(&text)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let view = sysapi::kernel::slot_of(&self.view);
            assemble::exec_in_view(&mut self.kernel, view, first.slot, &program)?;
            self.started = true;
            self.first_end = Kernel::process_file(first.machine).ok();
            eprintln!("hull keeper: started {} in process 1", program.args[0]);
            Ok(())
        }

        /// Starts `exec`'s process in the container, with `fds` as its
        /// descriptors: its number in the container, and the session
        /// that waits for it, with no caller yet.
        fn exec(
            &mut self,
            request: &ExecRequest,
            fds: Vec<OwnedFd>,
        ) -> Result<(u64, Session), String> {
            if !self.started {
                return Err(NOT_RUNNING.into());
            }
            let plan = self.plan()?;
            let process =
                plan::process_from(request.process.clone()).map_err(|error| error.to_string())?;
            let filter = seccomp::filter(plan.seccomp.as_ref(), plan.process.no_new_privileges)?;
            let descriptors: Vec<(u32, u32)> = fds
                .iter()
                .map(sysapi::kernel::slot_of)
                .zip(request.descriptors.iter().copied())
                .collect();
            let joined = self.joined(&plan);
            let (local, pid) = assemble::exec_process(
                &mut self.kernel,
                &joined,
                &process,
                filter.as_ref(),
                &descriptors,
            )?;
            // The process holds its own: the caller sees the end of its
            // output once the process ends.
            drop(fds);
            let end = Kernel::process_file(pid).ok();
            eprintln!("hull keeper: started {} for exec as {local} ({pid})", process.args[0]);
            Ok((local, Session { caller: None, pid, end, hangs_up: request.hangs_up }))
        }

        /// Sends `signal` to process 1, once it runs.
        fn signal_first(&self, signal: i32) -> Result<(), String> {
            let first = self.first.filter(|_| self.started).ok_or(NOT_RUNNING)?;
            let pid = libc::pid_t::try_from(first.machine).map_err(|_| NOT_RUNNING.to_string())?;
            sysapi::process::kill(pid, signal).map_err(|error| format!("kill: {error}"))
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

        /// Leaves in the state folder whether memory ran short for the
        /// container ([`stats::MEMORY_END`]).
        fn note_memory_end(&self) {
            let info = match resource_domain::info(&SYS, startup::SLOT_DOMAIN) {
                Ok(info) => info,
                Err(status) => {
                    eprintln!("hull keeper: the domain: {}", status_name(status.0));
                    return;
                }
            };
            let end = stats::memory_end(info.oom_stops, info.refused, self.kill_asked);
            if let Some(end) = end
                && let Err(error) = fs::write(self.dir.join(stats::MEMORY_END), end)
            {
                eprintln!("hull keeper: {}: {error}", stats::MEMORY_END);
            }
        }

        /// Stops the domain, drops process 1 if it never ran, and ends. A
        /// keeper that cannot stop the domain holds the container on.
        fn stop(&mut self) -> Result<(), String> {
            resource_domain::stop(&SYS, startup::SLOT_DOMAIN)
                .map_err(|status| format!("stopping the container: {}", status_name(status.0)))?;
            self.kill_asked = true;
            if !self.started
                && let Some(first) = self.first.take()
            {
                self.kernel.close(first.slot);
            }
            self.done = true;
            Ok(())
        }

        /// Tells each `exec` how its process ended, once the domain has
        /// stopped and ended it.
        fn end_sessions(&mut self) {
            for mut session in self.sessions.drain(..) {
                if let Some(end) = &session.end {
                    let _ = sysapi::poll::wait_readable(end, EXEC_END);
                }
                if !session.ended() {
                    eprintln!("hull keeper: process {} did not end with the domain", session.pid);
                }
            }
        }
    }

    impl Session {
        /// Whether the caller asks for the process to be hung up. One that
        /// left, or sent anything else, has the process killed, since no
        /// one else can wait for it.
        fn caller_hangs_up(&mut self) -> bool {
            let Some(caller) = &self.caller else { return false };
            let mut record = [0u8; 16];
            match sysapi::net::receive_now(caller, &mut record) {
                Ok(read) if &record[..read] == HANG_UP => return true,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return false,
                _ => {}
            }
            eprintln!("hull keeper: the caller of exec's {} left; killing it", self.pid);
            if let Ok(pid) = libc::pid_t::try_from(self.pid) {
                let _ = sysapi::process::kill(pid, libc::SIGKILL);
            }
            self.caller = None;
            false
        }

        /// Whether the process has ended and been waited for, and if so
        /// tells the caller its status.
        fn ended(&mut self) -> bool {
            let Ok(pid) = libc::pid_t::try_from(self.pid) else { return true };
            let status = match sysapi::process::try_wait(pid) {
                Ok(Some(status)) => status.into_raw(),
                Ok(None) => return false,
                // Not a child, which cannot be: nothing is left to wait for.
                Err(_) => return true,
            };
            if let Some(caller) = &self.caller {
                let line = format!("exited {status}");
                // A caller that has gone has nothing to be told.
                let _ = sysapi::net::send_with_fds(caller, line.as_bytes(), &[]);
            }
            true
        }
    }

    /// The image in the first of `folders` and its parents' in the rest,
    /// each read and checked, the parents as the image's.
    fn read_chain(folders: &[Dir]) -> Result<(Image, Vec<Image>), String> {
        let (folder, rest) = folders.split_first().ok_or("no image folder came")?;
        let image = Image::read(folder)?;
        let mut parents = Vec::with_capacity(rest.len());
        let mut named = image.header.parent.clone();
        for (depth, folder) in rest.iter().enumerate() {
            let name = named.take().ok_or("more parent images came than the image names")?;
            let said = |why: String| format!("parent image {} ({name}): {why}", depth + 1);
            let parent = Image::read(folder).map_err(said)?;
            image::check_parent(&image.header.id, &parent.header).map_err(said)?;
            named.clone_from(&parent.header.parent);
            parents.push(parent);
        }
        if named.is_some() {
            return Err("the image names more parent images than came".into());
        }
        Ok((image, parents))
    }

    /// Gives place `index` the address `change` says, or none.
    fn set_address(kernel: &mut Kernel, index: u32, change: &Change) -> Result<(), String> {
        let lease = match *change {
            Change::Bind { address, prefix, router } => Some((address, prefix, router)),
            Change::Unbind => None,
        };
        kernel.set_place_address(KEEPER_SPACE, index, lease)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hull::network::Definition;
    use crate::hull::plan::Protocol;

    fn exec_request(descriptors: Vec<u32>) -> ExecRequest {
        let process = Process {
            args: vec!["sh".into(), "-c".into(), "exit 3".into()],
            env: vec!["PATH=/bin".into()],
            cwd: "/".into(),
            ..Process::default()
        };
        ExecRequest { process, descriptors, hangs_up: false }
    }

    #[test]
    fn requests_go_as_records_and_come_back_the_same() {
        let limits = Limits {
            cpu_weight: Some(50),
            memory_pages: Some(16384),
            threads: None,
            cpu: CpuLimits {
                quota_ns: Some(50_000_000),
                idle: Some(false),
                cpus: Requested::parse("0-2,5").unwrap(),
                ..CpuLimits::default()
            },
            io: IoLimits { weight: Some(100), read_bytes: Some(1), ..IoLimits::default() },
        };
        for request in [
            Request::First(vec![0, 1, 2, 5]),
            Request::First(Vec::new()),
            Request::Start,
            Request::Exec(Box::new(exec_request(vec![0, 1, 2, 5]))),
            Request::Signal(15),
            Request::Kill(9),
            Request::Stop,
            Request::Update(limits.clone()),
            Request::Update(Limits::default()),
            Request::Connect(Join {
                network: Definition::new("lab", Some("10.89.0.0/24"), None).unwrap(),
                ip: Some("10.89.0.7".parse().unwrap()),
            }),
            Request::Connect(Join { network: Definition::default_network(), ip: None }),
            Request::Disconnect("lab".into()),
            Request::Publish(Publish {
                host: 8080,
                container: 80,
                protocol: Protocol::Tcp,
                address: Some("127.0.0.1".parse().unwrap()),
            }),
            Request::Publish(Publish {
                host: 53,
                container: 53,
                protocol: Protocol::Udp,
                address: None,
            }),
            Request::Unpublish(Unpublish {
                host: 8080,
                protocol: Protocol::Tcp,
                address: Some("127.0.0.1".parse().unwrap()),
            }),
            Request::Address,
            Request::Stats,
            Request::Pause,
            Request::Resume,
            Request::Frozen,
            Request::Top,
            Request::Checkpoint(CheckpointRequest {
                options: Options { leave_running: true, pre_dump: true, ..Options::default() },
                parent: Some("../parent".into()),
            }),
            Request::Checkpoint(CheckpointRequest { options: Options::default(), parent: None }),
            Request::Restore(RestoreRequest {
                frozen: true,
                tcp_established: true,
                file_locks: false,
                parents: 2,
            }),
        ] {
            assert_eq!(Request::parse(&request.line().unwrap()).unwrap(), request);
        }
        assert_eq!(Request::Disconnect("lab".into()).line().unwrap(), "disconnect lab");
        assert_eq!(Request::Address.line().unwrap(), "address");
        assert!(
            Request::line(&Request::Unpublish(Unpublish {
                host: 80,
                protocol: Protocol::Udp,
                address: None
            }))
            .unwrap()
            .starts_with("unpublish {")
        );
        assert!(Request::parse("connect").is_err());
        assert!(Request::parse("connect {}").is_err());
        assert!(Request::parse("disconnect").is_err());
        assert!(Request::parse("publish 8080").is_err());
        assert!(Request::parse("address please").is_err());
        assert_eq!(Request::Stats.line().unwrap(), "stats");
        assert!(Request::parse("stats now").is_err());
        assert_eq!(
            Request::Update(limits).line().unwrap(),
            "update 50 16384 - 100 1 - - - 50000000 - - 0 0-2,5 -"
        );
        for word in ["pause", "resume", "frozen", "top"] {
            assert!(Request::parse(&format!("{word} now")).is_err(), "{word}");
        }
        assert!(Request::parse("update 1 2").is_err());
        let idle = decode_limits("- - - - - - - - - - - 2 - -").unwrap();
        assert_eq!(idle.cpu.idle, Some(true));
        assert!(decode_limits("- - - - - - - - - - - - 3-1 -").is_err());
        assert_eq!(decode_limits("- - - - - - - - - - - - - -").unwrap(), Limits::default());
        assert_eq!(Request::First(vec![0, 1, 2]).line().unwrap(), "first 0 1 2");
        assert!(Request::parse("first 0 one").is_err());
        let exec = Request::Exec(Box::new(exec_request(vec![0]))).line().unwrap();
        assert!(exec.starts_with(r#"exec {"process":{"user":{"uid":0,"gid":0},"args":["sh""#));
        assert!(exec.ends_with(r#""descriptors":[0],"hangs_up":false}"#), "{exec}");
        assert!(Request::parse("kill TERM").is_err());
        assert!(Request::parse("exec {}").is_err());
        assert!(Request::parse("checkpoint {}").is_err());
        let restore = r#"{"frozen":false,"tcp_established":false,"file_locks":false,"parents":17}"#;
        assert_eq!(
            Request::parse(&format!("restore {restore}")).unwrap_err(),
            "a restore with 17 parent images, where 16 is the most"
        );
        assert!(Request::parse("view").is_err());
        assert!(Request::parse("dance").is_err());
    }

    #[test]
    fn an_exit_record_gives_the_wait_status() {
        assert_eq!(exit_status(b"exited 768"), Some(768));
        assert_eq!(exit_status(b"exited 9"), Some(9));
        assert_eq!(exit_status(b""), None);
        assert_eq!(exit_status(b"ok"), None);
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

    /// A keeper that answers each of `connections` with `serve`.
    fn keeper(
        dir: &Path,
        connections: usize,
        serve: impl Fn(&UnixStream) + Send + 'static,
    ) -> std::thread::JoinHandle<()> {
        let listener = listen(&socket(dir)).unwrap();
        listener.set_nonblocking(false).unwrap();
        std::thread::spawn(move || {
            for _ in 0..connections {
                let (client, _) = listener.accept().unwrap();
                serve(&connection(client));
            }
        })
    }

    #[test]
    fn an_answer_is_ok_or_a_refusal_with_its_reason() {
        let dir = folder("answer");
        let server = keeper(&dir, 2, |stream| {
            let (request, fds) = request_of(stream).unwrap();
            assert!(fds.is_empty());
            let reply = match request {
                Request::Start => Ok(String::new()),
                _ => Err("no such thing".to_string()),
            };
            answer(stream, &reply);
        });
        assert_eq!(ask(&dir, &Request::Start), Ok(()));
        assert_eq!(ask(&dir, &Request::Stop).unwrap_err(), Some("no such thing".into()));
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_exec_brings_its_descriptors_in_order_and_hears_how_its_process_ended() {
        let dir = folder("exec");
        // More than one record carries, so that the rest come after it.
        let count = FDS_MAX + 4;
        let server = keeper(&dir, 1, move |stream| {
            let (request, fds) = request_of(stream).unwrap();
            let Request::Exec(exec) = request else { panic!("{request:?}") };
            assert_eq!(*exec, exec_request((3..).take(count).collect()));
            assert_eq!(fds.len(), count);
            for (n, fd) in (0u8..).zip(&fds) {
                sysapi::fd::write(fd, &[n]).unwrap();
            }
            answer(stream, &Ok("7 5007".into()));
            sysapi::net::send_with_fds(stream, b"exited 768", &[]).unwrap();
        });
        let pipes: Vec<(OwnedFd, OwnedFd)> =
            (0..count).map(|_| sysapi::fd::pipe().unwrap()).collect();
        let ends: Vec<BorrowedFd<'_>> = pipes.iter().map(|(_, write)| write.as_fd()).collect();
        let request = exec_request((3..).take(count).collect());
        let session = exec(&dir, &request, &ends).unwrap();
        assert_eq!(session.machine, 5007);
        assert!(session.marked().is_none(), "a process has the mark only when its caller says so");
        assert_eq!(session.wait().unwrap(), 768);
        for (n, (read, _)) in (0u8..).zip(&pipes) {
            let mut byte = [0u8; 1];
            assert_eq!(sysapi::fd::read(read, &mut byte).unwrap(), 1);
            assert_eq!(byte[0], n);
        }
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_marked_process_is_hung_up_through_the_keeper_and_still_waited_for() {
        let dir = folder("hang-up");
        let server = keeper(&dir, 1, |stream| {
            let (request, _) = request_of(stream).unwrap();
            assert!(matches!(request, Request::Exec(asked) if asked.hangs_up));
            answer(stream, &Ok("7 5007".into()));
            let mut record = [0u8; 16];
            let read =
                receive(stream, &mut record, &mut Vec::new(), 0).expect("the caller's record");
            assert_eq!(&record[..read], HANG_UP);
            // A process that SIGHUP ended.
            sysapi::net::send_with_fds(stream, b"exited 1", &[]).unwrap();
        });
        let marked = ExecRequest { hangs_up: true, ..exec_request(Vec::new()) };
        let session = exec(&dir, &marked, &[]).unwrap();
        let passing_on = session.marked().expect("another hold of it");
        passing_on.hang_up().unwrap();
        assert_eq!(session.wait().unwrap(), 1);
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn process_1_is_asked_for_with_its_descriptors_and_its_number_comes_back() {
        let dir = folder("first");
        let server = keeper(&dir, 1, |stream| {
            let (request, fds) = request_of(stream).unwrap();
            assert_eq!(request, Request::First(vec![0, 1, 2]));
            assert_eq!(fds.len(), 3);
            answer(stream, &Ok("1 4001".into()));
        });
        let (_read, write) = sysapi::fd::pipe().unwrap();
        let fds = [write.as_fd(); 3];
        assert_eq!(first(&dir, &[0, 1, 2], &fds, &|| true), Ok(4001));
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_keeper_that_ended_as_it_started_makes_no_process_1() {
        let dir = folder("first-none");
        let ended = first(&dir, &[], &[], &|| false).unwrap_err();
        assert_eq!(ended, "the keeper ended as it started");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_keeper_that_ends_first_leaves_no_status_and_a_refusal_starts_nothing() {
        let dir = folder("ended");
        let server = keeper(&dir, 2, |stream| {
            let (request, _) = request_of(stream).unwrap();
            let Request::Exec(exec) = request else { panic!("{request:?}") };
            if exec.process.args[0] == "sh" {
                answer(stream, &Ok("2 4002".into()));
            } else {
                answer(stream, &Err(crate::hull::assemble::not_found("nope")));
            }
        });
        let session = exec(&dir, &exec_request(Vec::new()), &[]).unwrap();
        let ended = session.wait().unwrap_err();
        assert_eq!(ended.kind(), io::ErrorKind::UnexpectedEof);
        let mut missing = exec_request(Vec::new());
        missing.process.args = vec!["nope".into()];
        assert_eq!(
            exec(&dir, &missing, &[]).unwrap_err(),
            Some(crate::hull::assemble::not_found("nope"))
        );
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn pair() -> (UnixStream, UnixStream) {
        let (ours, keepers) = Socket::pair(Domain::UNIX, Type::SEQPACKET, None).unwrap();
        (connection(ours), connection(keepers))
    }

    #[test]
    fn an_exec_whose_descriptors_do_not_come_is_refused() {
        let (ours, keepers) = pair();
        let (_read, write) = sysapi::fd::pipe().unwrap();
        let line = Request::Exec(Box::new(exec_request(vec![0, 1]))).line().unwrap();
        sysapi::net::send_with_fds(&ours, line.as_bytes(), &[write.as_fd()]).unwrap();
        sysapi::net::send_with_fds(&ours, MORE_FDS, &[]).unwrap();
        let refused = request_of(&keepers).unwrap_err();
        assert_eq!(refused, "the exec named 2 descriptors and sent 1");
    }

    #[test]
    fn a_checkpoint_and_a_restore_bring_as_many_descriptors_as_they_say() {
        let (read, write) = sysapi::fd::pipe().unwrap();
        let restore =
            RestoreRequest { frozen: false, tcp_established: false, file_locks: false, parents: 1 };
        let checkpoint =
            CheckpointRequest { options: Options::default(), parent: Some("../parent".into()) };
        for (request, count) in
            [(Request::Restore(restore), 6), (Request::Checkpoint(checkpoint), 3)]
        {
            let (ours, keepers) = pair();
            let fds = [read.as_fd(), write.as_fd()].repeat(count / 2 + 1);
            send_request(&ours, &request.line().unwrap(), &fds[..count]).unwrap();
            let (asked, got) = request_of(&keepers).unwrap();
            assert_eq!((asked, got.len()), (request, count));
        }
    }

    #[test]
    fn a_process_longer_than_a_record_is_not_sent() {
        let (ours, _keepers) = pair();
        let mut request = exec_request(Vec::new());
        request.process.env.push(format!("BIG={}", "x".repeat(RECORD_MAX)));
        let refused = send_exec(&ours, &request, &[]).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn no_keeper_is_no_answer() {
        let dir = folder("none");
        assert_eq!(ask(&dir, &Request::Stop).unwrap_err(), None);
        assert_eq!(exec(&dir, &exec_request(Vec::new()), &[]).unwrap_err(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_keeper_whose_path_an_address_does_not_hold_answers() {
        let (dir, top) = unix::tests::long_folder("keeper-long");
        let server = keeper(&dir, 1, |stream| {
            assert_eq!(request_of(stream).unwrap().0, Request::Stats);
            answer(stream, &Ok("{}".into()));
        });
        assert_eq!(ask_for(&dir, &Request::Stats), Ok("{}".into()));
        server.join().unwrap();
        std::fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn a_keeper_that_cannot_be_reached_is_not_one_that_ended() {
        // A listener of another type, which connect(2) refuses with neither
        // of the errors that say no one listens.
        let dir = folder("unreachable");
        let _other = std::os::unix::net::UnixListener::bind(socket(&dir)).unwrap();
        let why = ask(&dir, &Request::Stats).unwrap_err().unwrap();
        assert!(why.starts_with(&format!("{}: ", socket(&dir).display())), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
