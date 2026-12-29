// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `bundle develop --trace`: all that an app under development asks of the
//! system, with where in its program it did and what it said it was doing
//! (ADR 1249).
//!
//! The runner has the kernel trace the app from its first system call
//! (radix-process(2)'s `trace_new`), as it does to follow what an app is
//! refused ([`super::advice`]), which a traced run does without: a process
//! has one trace. The app also has a pipe that a program made with DukUI
//! writes marks to (`sysapi::marks`). Two threads of the runner turn both
//! into a `dkv::trace`:
//!
//! - One reads, and nothing else. The app waits while its trace is full, so
//!   what is read is put aside, up to [`WAITING_MOST`] bytes. What comes when
//!   that is full is dropped and counted: a slow way to the developer's
//!   computer must not slow the app.
//! - One tells: what each call went to ([`calls`]), from where in the program
//!   ([`stacks`]), and each thing once ([`telling`]). It hands on pieces that
//!   `bundle develop` puts between its news.
//!
//! The data of the app's reads and writes ends in the second of these unless
//! its developer asked for it: this is the first that sees it, and nothing
//! after it is told that there was any.
//!
//! An installed app is never traced. The option is `bundle develop`'s, and
//! the runner, which works for whoever asks authd for a run, refuses it for
//! an app that bundled did not take from its developer's folder ([`may`]).
//!
//! Where to start when a trace lacks something: `rtrace -f` on the app shows
//! the calls as the kernel's records have them.

mod calls;
mod stacks;
mod telling;

use std::cell::Cell;
use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, SystemTime};

use dkv::trace::{About, Began, Call, Doing, Ended, Frame, Lost, Part, Span};
use radix_abi::trace::{TraceEvent, TraceFlags, TraceRecordFlags};
use radix_abi::{Status, process};
use sysapi::marks::{self, Mark};
use sysapi::poll::{PollFd, poll};
use sysapi::process::{UsageOf, usage};

use self::calls::Slots;
use self::stacks::Stacks;
use self::telling::Telling;
use super::run::Plan;
use crate::rtrace::{self, Record};
use crate::util;

/// The descriptor on which an app finds the pipe for its marks: the first
/// behind the standard ones.
pub(crate) const MARKS: u32 = 3;

/// How many bytes of records the kernel holds for the reader: the most that
/// a pipe does. The app waits when that is full, and a call's record can be
/// five kilobytes.
const KERNELS: usize = 1 << 20;

/// How many bytes of records and marks wait to be told before more are
/// dropped: what a busy app makes in several seconds.
const WAITING_MOST: usize = 64 << 20;

/// From how many bytes on a piece is handed on while more is there to tell.
/// The longest part fits behind it in `dkv::develop::TRACE_MOST`.
const PIECE: usize = 64 << 10;

/// How long the reader leaves a busy app alone after it read little: long
/// enough for records to gather, as each time it is woken costs the app, and
/// well below what fills the kernel's buffer.
const NAP: Duration = Duration::from_millis(1);

/// How long the runner waits, once the app has ended, for the next piece of
/// its trace to be taken. As long as pieces go out, it waits for the rest.
const PATIENCE: Duration = Duration::from_secs(10);

/// What of a trace somebody asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wanted {
    /// The data of reads and writes too.
    pub(crate) data: bool,
}

/// Takes a piece of a trace.
pub(crate) type Taker = Arc<dyn Fn(Vec<u8>) + Send + Sync>;

/// How a run is traced, if it is: until its app first starts. An app that starts
/// itself again ends its trace with the first program that ran.
#[derive(Default)]
pub(crate) struct Asked(Cell<Option<(Wanted, Taker)>>);

impl Asked {
    /// As `wanted`, and what comes of it goes to `to`.
    pub(crate) fn new(wanted: Wanted, to: Taker) -> Asked {
        Asked(Cell::new(Some((wanted, to))))
    }

    /// Whether the next start of the app is traced.
    pub(crate) fn is_next(&self) -> bool {
        let asked = self.0.take();
        let is_next = asked.is_some();
        self.0.set(asked);
        is_next
    }
}

/// Whether a run may be traced: of an app from its developer's folder,
/// `developed`, in its sandbox, `boxed`.
///
/// # Errors
///
/// For any other, in words.
pub(super) fn may(developed: bool, boxed: bool) -> Result<(), String> {
    if !developed {
        return Err("it is installed, and only an app that runs from its developer's folder \
                    is traced"
            .into());
    }
    if !boxed {
        return Err("it runs outside a sandbox, and only an app in its own is traced".into());
    }
    Ok(())
}

/// The setting of an app's environment by which it finds the pipe for its
/// marks.
pub(super) fn setting() -> String {
    format!("{}={MARKS}", marks::VARIABLE)
}

/// How the kernel traces the app: all its calls, those of what it starts too,
/// with their paths and with where in the program they were made.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub(crate) const FLAGS: TraceFlags =
    TraceFlags::CHILDREN.union(TraceFlags::DATA).union(TraceFlags::CALLER);

/// The tracing of one start of an app, made ready before its sandbox is
/// built.
pub(crate) struct Tracing {
    to: Taker,
    teller: Teller,
    /// The app's marks, and the end it writes them to.
    marks: (OwnedFd, OwnedFd),
}

impl Tracing {
    /// To trace the program `plan` starts; none for a run that is not.
    ///
    /// # Errors
    ///
    /// When there is nothing to trace it with. The run is for its trace, so
    /// it does not go on without.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn of(plan: &Plan<'_>) -> Result<Option<Tracing>, String> {
        let asked = plan.developed.and_then(|developed| developed.trace.0.take());
        let Some((wanted, to)) = asked else { return Ok(None) };
        let failed = |what: &str, err: io::Error| format!("{what}: {}", util::strip_os_error(&err));
        let program = plan.program.try_clone().map_err(|e| failed("its program", e))?;
        let marks = sysapi::fd::pipe().map_err(|e| failed("a pipe for its marks", e))?;
        let stacks = Stacks::new(plan.path, &plan.sealed.path, program.into());
        let manifest = &plan.sealed.manifest;
        let about = About {
            name: manifest.name.to_string(),
            id: manifest.full_id(),
            version: manifest.version.to_string(),
            system: concat!("Dukovo ", env!("CARGO_PKG_VERSION")).into(),
        };
        let teller = Teller::new(wanted, stacks, about, name_of(plan.path));
        Ok(Some(Tracing { to, teller, marks }))
    }

    /// The end of the pipe that the app writes its marks to.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn marks(&self) -> &OwnedFd {
        &self.marks.1
    }

    /// Traces the app's process `number` by `trace`, on threads of its own,
    /// until it ends.
    ///
    /// # Errors
    ///
    /// When a thread cannot be started.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn start(self, trace: File, number: u64) -> io::Result<Running> {
        let Tracing { to, mut teller, marks: (marks, theirs) } = self;
        // The app has its own: once it closes that, there are no more.
        drop(theirs);
        let (over, is_over) = sysapi::fd::pipe()?;
        // One that stays as it was is read too, and the app waits more often.
        let _ = sysapi::fd::set_pipe_size(&trace, KERNELS);
        let (ending, ends) = mpsc::channel();
        let (saying, said) = mpsc::channel();
        let went = Arc::new(AtomicU64::new(0));
        let (put_aside, waiting) = mpsc::channel();
        let queue =
            Queue { to: put_aside, waiting: Arc::default(), lost: [0; 2], caller: Vec::new() };
        let taken = Arc::clone(&queue.waiting);
        let thread = |name: &str| std::thread::Builder::new().name(name.into());
        thread("trace-read").spawn(move || read(trace.into(), marks, over, queue))?;
        let pieces = Arc::clone(&went);
        thread("trace-tell").spawn(move || {
            teller.begins(number);
            teller.tell(&waiting, &taken, &mut |piece| {
                to(piece);
                pieces.fetch_add(1, Ordering::Relaxed);
            });
            if let Ok((code, ran)) = ends.recv() {
                teller.ends(code, ran);
            }
            to(teller.telling.take());
            // The runner may have waited long enough.
            let _ = saying.send(());
        })?;
        let before = ran_so_far();
        Ok(Running { is_over, ending, said, went, before })
    }
}

/// How long the children that this program waited for ran on a processor.
fn ran_so_far() -> Duration {
    usage(UsageOf::Children).map_or(Duration::ZERO, |used| used.user + used.system)
}

/// The threads that trace a running app.
pub(crate) struct Running {
    /// Closed to say that the app ended.
    is_over: OwnedFd,
    ending: Sender<(i32, Duration)>,
    said: Receiver<()>,
    /// How many pieces went out.
    went: Arc<AtomicU64>,
    before: Duration,
}

impl Running {
    /// The app was waited for and ended with `code`: waits until all of its
    /// trace went out, or until [`PATIENCE`] passed with none of it going.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn ended(self, code: i32) {
        let ran = ran_so_far().saturating_sub(self.before);
        let _ = self.ending.send((code, ran));
        drop(self.is_over);
        let mut went = 0;
        while let Err(RecvTimeoutError::Timeout) = self.said.recv_timeout(PATIENCE) {
            let now = self.went.load(Ordering::Relaxed);
            if now == went {
                return;
            }
            went = now;
        }
    }
}

/// Something that was read and is still to be told.
#[derive(Debug, PartialEq, Eq)]
enum Chunk {
    /// Whole records of the kernel's.
    Calls(Vec<u8>),
    /// Whole marks of the app's.
    Marks(Vec<u8>),
    /// So many calls, and so many marks, were dropped here.
    Dropped {
        counts: [u64; 2],
        /// Where the last of these calls was made that says what the app has
        /// mapped to run; empty if none does. No later call says it again.
        caller: Vec<u8>,
    },
}

impl Chunk {
    /// How many bytes were read for it.
    fn len(&self) -> usize {
        match self {
            Chunk::Calls(bytes) | Chunk::Marks(bytes) => bytes.len(),
            Chunk::Dropped { .. } => 0,
        }
    }
}

/// Where the reader puts things aside.
struct Queue {
    to: Sender<Chunk>,
    /// How many bytes wait there.
    waiting: Arc<AtomicUsize>,
    /// How many calls and marks were dropped and not said to be, and where
    /// one of the calls was made ([`Chunk::Dropped`]).
    lost: [u64; 2],
    caller: Vec<u8>,
}

impl Queue {
    /// Puts `chunk` aside, or drops the `counts` calls and marks in it if too
    /// much waits.
    fn put(&mut self, chunk: Chunk, counts: [u64; 2]) {
        let length = chunk.len();
        if length == 0 {
            return;
        }
        if self.waiting.load(Ordering::Relaxed) + length > WAITING_MOST {
            for (lost, count) in self.lost.iter_mut().zip(counts) {
                *lost += count;
            }
            if let Chunk::Calls(mut bytes) = chunk {
                let callers = rtrace::split_records(&mut bytes).into_iter().map(|call| call.caller);
                if let Some(caller) = callers.rev().find(|caller| stacks::says_mapped(caller)) {
                    self.caller = caller;
                }
            }
            return;
        }
        self.says_lost();
        self.waiting.fetch_add(length, Ordering::Relaxed);
        // The other thread ends after this one.
        let _ = self.to.send(chunk);
    }

    /// Says what was dropped since it was said last.
    fn says_lost(&mut self) {
        if self.lost != [0; 2] {
            let (counts, caller) =
                (std::mem::take(&mut self.lost), std::mem::take(&mut self.caller));
            let _ = self.to.send(Chunk::Dropped { counts, caller });
        }
    }
}

/// Reads the kernel's `trace` and the app's `marks` until both end, or until
/// `over` is closed and neither has more: what the app started may run on.
fn read(trace: OwnedFd, marks: OwnedFd, over: OwnedFd, mut queue: Queue) {
    let mut buffer = vec![0u8; KERNELS];
    let (mut trace, mut marks, mut over) = (Some(trace), Some(marks), Some(over));
    let (mut calls, mut said) = (Vec::new(), Vec::new());
    // How much was read once the app had ended.
    let mut after = 0;
    while trace.is_some() || marks.is_some() {
        let ready = {
            let mut fds = [&trace, &marks, &over]
                .map(|fd| PollFd::optional(fd.as_ref().map(AsFd::as_fd), libc::POLLIN));
            // Once the app ended, only what is there already is read.
            match poll(&mut fds, over.is_none().then_some(Duration::ZERO)) {
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
                Ok(_) => fds.map(|fd| fd.revents() != 0),
            }
        };
        if ready == [false; 3] {
            break;
        }
        let mut read = [0; 2];
        if ready[0] {
            read[0] = read_into(&mut trace, &mut buffer, &mut calls);
            let (length, count) = rtrace::whole_records(&calls);
            queue.put(Chunk::Calls(calls.drain(..length).collect()), [count, 0]);
        }
        if ready[1] {
            read[1] = read_into(&mut marks, &mut buffer, &mut said);
            let (length, count) = marks::whole(&said);
            queue.put(Chunk::Marks(said.drain(..length).collect()), [0, count]);
        }
        if over.is_none() {
            // All that the app itself did fits in the two pipes. What it
            // started may go on writing for ever.
            after += read[0] + read[1];
            if after > 2 * buffer.len() {
                break;
            }
        } else if ready[2] {
            over = None;
        } else if read.into_iter().max() < Some(buffer.len() / 4) {
            std::thread::sleep(NAP);
        }
    }
    queue.says_lost();
}

/// Reads once from `fd` to the end of `to`, by way of `buffer`: how many
/// bytes. At its end, `fd` is closed.
fn read_into(fd: &mut Option<OwnedFd>, buffer: &mut [u8], to: &mut Vec<u8>) -> usize {
    let Some(from) = fd else { return 0 };
    match sysapi::fd::read(&*from, buffer) {
        Err(err) if err.kind() == io::ErrorKind::Interrupted => 0,
        Ok(0) | Err(_) => {
            *fd = None;
            0
        }
        Ok(read) => {
            to.extend_from_slice(&buffer[..read]);
            read
        }
    }
}

/// Turns what was read into the parts of a trace.
struct Teller {
    wanted: Wanted,
    telling: Telling,
    stacks: Stacks,
    slots: Slots,
    about: About,
    /// The text of the name of each process that is known.
    processes: HashMap<u64, u32>,
    /// The process and the text of the name of each thread that is.
    threads: HashMap<u64, (u64, u32)>,
    /// The name of the app's program.
    program: String,
    /// The app's process.
    number: u64,
    /// What tracing took of the app, and when it ended.
    spent_ns: u64,
    ended_ns: Option<u64>,
}

/// The most processes, and the most threads, that are known at a time: more
/// than a computer runs of one app. Past it, all are said again.
const KNOWN_MOST: usize = 1 << 14;

impl Teller {
    fn new(wanted: Wanted, stacks: Stacks, about: About, program: &str) -> Teller {
        let telling = Telling::new(sysapi::time::monotonic_ns());
        Teller {
            wanted,
            telling,
            stacks,
            slots: Slots::default(),
            about,
            processes: HashMap::new(),
            threads: HashMap::new(),
            program: program.into(),
            number: 0,
            spent_ns: 0,
            ended_ns: None,
        }
    }

    /// The app is process `number`.
    fn begins(&mut self, number: u64) {
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
        let ago = sysapi::time::monotonic_ns().saturating_sub(self.telling.began_ns());
        let unix = since.saturating_sub(Duration::from_nanos(ago)).as_millis();
        let unix_ms = u64::try_from(unix).unwrap_or(0);
        self.telling.put(&Part::Began(Began { unix_ms, data: self.wanted.data }));
        self.telling.put(&Part::About(&self.about.text()));
        self.number = number;
        self.slots = Slots::new(number, &mut self.telling);
        let name = self.telling.text(&self.program);
        self.process(number, 0, name);
    }

    /// Tells what comes through `waiting` until its other end is closed, in
    /// pieces that `to` is given. `held` is how many bytes wait there.
    fn tell(&mut self, waiting: &Receiver<Chunk>, held: &AtomicUsize, to: &mut dyn FnMut(Vec<u8>)) {
        loop {
            let chunk = match waiting.try_recv() {
                Ok(chunk) => chunk,
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {
                    if self.telling.len() > 0 {
                        to(self.telling.take());
                    }
                    let Ok(chunk) = waiting.recv() else { return };
                    chunk
                }
            };
            let length = chunk.len();
            match chunk {
                Chunk::Calls(mut bytes) => {
                    for record in rtrace::split_records(&mut bytes) {
                        self.record(&record);
                        if self.telling.len() >= PIECE {
                            to(self.telling.take());
                        }
                    }
                }
                Chunk::Marks(bytes) => {
                    let mut rest = &bytes[..];
                    while let Some((mark, length)) = marks::read(rest) {
                        self.mark(&mark);
                        rest = &rest[length..];
                        if self.telling.len() >= PIECE {
                            to(self.telling.take());
                        }
                    }
                }
                Chunk::Dropped { counts: [calls, marks], caller } => {
                    self.caller(&caller);
                    let time_ns = self.telling.at(sysapi::time::monotonic_ns());
                    self.lost(time_ns, Lost::Calls, calls);
                    self.lost(time_ns, Lost::Marks, marks);
                }
            }
            held.fetch_sub(length, Ordering::Relaxed);
        }
    }

    /// `count` of `what` are missing, as was heard at `time_ns` of the trace.
    fn lost(&mut self, time_ns: u64, what: Lost, count: u64) {
        if count == 0 {
            return;
        }
        self.telling.put(&Part::Lost { time_ns, what, count });
        if what == Lost::Calls {
            self.slots.forget();
        }
    }

    /// Tells one record of the kernel's.
    fn record(&mut self, record: &Record) {
        if record.flags.contains(TraceRecordFlags::LOST) {
            self.lost(self.telling.at(record.time_ns), Lost::Calls, 1);
        }
        let event = |event: TraceEvent| record.event == event.raw();
        if event(TraceEvent::Exit) {
            self.slots.ended(record.process);
            if record.process == self.number {
                self.ended_ns = Some(record.time_ns);
            }
        } else if event(TraceEvent::Fork) {
            // It is what its parent is until it runs another program.
            let name = self.processes.get(&record.process).copied().unwrap_or(0);
            self.process(record.value, record.process, name);
            self.slots.forked(record.process, record.value);
        } else if event(TraceEvent::Exec) {
            let path = String::from_utf8_lossy(&record.data_in);
            let name = self.telling.text(name_of(path.trim_end_matches('\0')));
            // The app's own program is opened by a path of the runner's.
            if record.process != self.number || !self.processes.contains_key(&record.process) {
                self.process(record.process, self.number, name);
            }
        } else if event(TraceEvent::Call) {
            self.call(record);
        }
    }

    /// Process `process`, which `parent` started, runs the program whose
    /// name is the text `name`.
    fn process(&mut self, process: u64, parent: u64, name: u32) {
        if self.processes.len() >= KNOWN_MOST {
            self.processes.clear();
        }
        self.processes.insert(process, name);
        self.telling.put(&Part::Process { process, parent, name });
    }

    /// Thread `thread` is of `process` and has the text `name` as its name,
    /// or the one it has already if that is 0.
    fn thread(&mut self, thread: u64, process: u64, name: u32) {
        let known = self.threads.get(&thread).copied();
        if known.is_some_and(|known| known.0 == process && (name == 0 || known.1 == name)) {
            return;
        }
        if !self.processes.contains_key(&process) {
            self.process(process, self.number, 0);
        }
        if self.threads.len() >= KNOWN_MOST {
            self.threads.clear();
        }
        self.threads.insert(thread, (process, name));
        self.telling.put(&Part::Thread { thread, process, name });
    }

    /// What `caller`, the last part of a call's record, says besides.
    fn caller(&mut self, caller: &[u8]) -> Option<stacks::Caller> {
        let caller = self.stacks.caller(caller)?;
        self.spent_ns = caller.spent_ns;
        Some(caller)
    }

    /// Tells a call, unless the app made it for its trace.
    fn call(&mut self, record: &Record) {
        // First of all, as every call can say something of the stack and of
        // what tracing takes, those that are not told included.
        let caller = self.caller(&record.caller);
        let Some(seen) = self.slots.call(record, &mut self.telling) else { return };
        self.thread(record.thread, record.process, 0);
        if record.label == process::SET_THREAD_NAME && record.status == 0 {
            let of = if record.args[2] == 0 { record.thread } else { record.args[2] };
            let name = self.telling.text(&String::from_utf8_lossy(&record.data_in));
            self.thread(of, record.process, name);
        }
        let stack = caller.map_or(0, |caller| self.telling.stack(caller.frames));
        let error = match record.status {
            0 => 0,
            status => {
                let error = io::Error::from_raw_os_error(crate::sys::errno_of(Status(status)));
                self.telling.text(&util::strip_os_error(&error))
            }
        };
        let call = Call {
            thread: record.thread,
            start_ns: self.telling.at(record.time_ns),
            took_ns: record.duration_ns,
            waited_ns: record.value,
            name: self.telling.text(&rtrace::call_name(record)),
            to: seen.to,
            subject: seen.subject,
            amount: seen.amount,
            error,
            stack,
        };
        self.telling.put(&Part::Call(call));
        if self.wanted.data && seen.amount > 0 {
            let (input, output) = (calls::data_in(record), &record.data_out);
            self.telling.put(&Part::Data { input, output });
        }
    }

    /// Tells something the app says of itself. It says which thread it was,
    /// and can say anything.
    fn mark(&mut self, mark: &Mark<'_>) {
        match *mark {
            Mark::Span(span) => {
                self.thread(span.thread, self.number, 0);
                let doing = Doing::of(span.doing.into());
                let name = match doing {
                    Doing::Command => self.telling.text(&command_name(span.name)),
                    _ => self.telling.text(span.name),
                };
                let part = Span {
                    thread: span.thread,
                    start_ns: self.telling.at(span.start_ns),
                    took_ns: span.end_ns.saturating_sub(span.start_ns),
                    doing,
                    name,
                    file: self.telling.text(span.file),
                    line: span.line,
                    by_person: span.by_person,
                    frame: span.frame,
                };
                self.telling.put(&Part::Span(part));
            }
            Mark::Frame(frame) => {
                self.thread(frame.thread, self.number, 0);
                let known = |ns: u64| if ns == 0 { 0 } else { self.telling.at(ns) };
                let part = Frame {
                    number: frame.number,
                    thread: frame.thread,
                    start_ns: self.telling.at(frame.start_ns),
                    took_ns: frame.end_ns.saturating_sub(frame.start_ns),
                    due_ns: known(frame.due_ns),
                    shown_ns: known(frame.shown_ns),
                    refresh_ns: frame.refresh_ns,
                };
                self.telling.put(&Part::Frame(part));
            }
            Mark::Lost(count) => {
                let time_ns = self.telling.at(sysapi::time::monotonic_ns());
                self.lost(time_ns, Lost::Marks, count.into());
            }
        }
    }

    /// The app ended with `code` and ran on a processor for `ran`.
    fn ends(&mut self, code: i32, ran: Duration) {
        let ended_ns = self.ended_ns.unwrap_or_else(sysapi::time::monotonic_ns);
        self.telling.put(&Part::Ended(Ended {
            time_ns: self.telling.at(ended_ns),
            code,
            ran_ns: u64::try_from(ran.as_nanos()).unwrap_or(u64::MAX),
            spent_ns: self.spent_ns,
        }));
    }
}

/// The command `said`, which ends with its ID, as the app's code names it:
/// `Library: SortByDate` for `Library: sort-by-date`.
fn command_name(said: &str) -> String {
    let (of, id) = said.rsplit_once(": ").unwrap_or(("", said));
    let mut name = String::with_capacity(said.len());
    if !of.is_empty() {
        name.extend([of, ": "]);
    }
    for word in id.split('-') {
        let mut letters = word.chars();
        name.extend(letters.next().map(|first| first.to_ascii_uppercase()));
        name.push_str(letters.as_str());
    }
    name
}

/// The name of the program at `path`.
fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

#[cfg(test)]
mod tests;
