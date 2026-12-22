// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The follows of the log (ADR 0518) and of containers (ADR 1150): what
//! admind keeps of each, and the task that reads one and tells its tab. The
//! routes, `GET /api/1/logs/follow` and `GET /api/1/containers/follow`,
//! are `routes::follow`'s.
//!
//! A follow is one command for as long as the page follows: authd starts
//! `log --output json --follow --lines 0`, or `containers follow --output
//! json`, on two pipes whose read ends admind keeps, its output and its
//! errors. Each line of its output is a JSON value, which the task sends as
//! a server-sent event:
//!
//! - `command`, once: `{"shown": "elevate log --output json ..."}`;
//! - of the log, `record`, a record each, as log prints it;
//! - of containers, `stats`, what they use, and `line`, a line of a
//!   container's log, each as `containers follow` prints it;
//! - `skipped`, `{"count": N}`, when more than [`PER_SECOND`] records or
//!   lines came in a second: the first are sent, then the count. The old
//!   lines of a container's log that were asked for are all sent and not
//!   counted among them, as fast as the tab takes them;
//! - `ended`, `{"why": W}`, before the stream closes, with `error`, the
//!   command's last line of errors, when it is `failed`.
//!
//! [`Why`] says each reason. A session has one follow of each [`Subject`]: a
//! second ends the first (`replaced`). admind runs [`FOLLOWS_MAX`] at once,
//! each for [`FOLLOW_TIME`] at most, and ends one whose tab leaves
//! [`UNSENT_MAX`] unread, or takes too little of the old lines for
//! [`KEEP_TIME`]. When admind ends a follow, it asks authd to end its
//! process, which authd reaps; authd also ends it by itself when the
//! session ends, and, for one that runs as an administrator, when the
//! session locks.

use std::cell::Cell;
use std::collections::HashMap;
use std::convert::Infallible;
use std::future::{Future, poll_fn};
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::pin::{Pin, pin};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{self, Poll};
use std::time::Duration;

use accounts::console::{Console, Owner, What};
use bytes::Bytes;
use http_body::Frame;
use serde_json::{Value, json};
use sysapi::fd;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, BufReader};
use tokio::net::unix::pipe;
use tokio::sync::{Notify, mpsc};
use tokio::time::{Instant, sleep_until};

use accounts::request::Answer;

use super::authd;
use super::errors::{self, Attempt, Failure, Kind};
use super::shared::{Shared, unix_now};

/// The most follows admind runs at once, of every session together.
pub const FOLLOWS_MAX: usize = 16;

/// How long a follow lasts: an hour, or a minute in the lab's build, for
/// the boot test.
pub const FOLLOW_TIME: Duration =
    if cfg!(feature = "lab") { Duration::from_secs(60) } else { Duration::from_secs(3600) };

/// How long a refused follow is told to wait before it asks again.
pub const RETRY_AFTER: u64 = 30;

/// The most records and lines sent in a second; the rest are counted.
const PER_SECOND: u32 = 100;

/// The most bytes a tab may leave unread before its follow ends.
const UNSENT_MAX: usize = 256 * 1024;

/// The most events waiting for the tab: far more than a second's.
const QUEUED_MAX: usize = 1024;

/// The events there is room for past those: the last count of what was
/// skipped, and why the follow ended.
const LAST: usize = 2;

/// The longest line of a command's output read: a longer one is skipped.
/// It has room for what 250 containers use, in one line.
const LINE_MAX: usize = 64 * 1024;

/// The most of a command's last line of errors kept.
const ERROR_MAX: usize = 1024;

/// How long a stream may say nothing.
const KEEP_TIME: Duration = Duration::from_secs(25);

/// Why a follow ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The session locked, and the follow ran as an administrator.
    Locked,
    /// The session's unlock ran out, likewise.
    UnlockEnded,
    /// The session ended.
    SessionEnded,
    /// The session began another follow of the same kind.
    Replaced,
    /// [`FOLLOW_TIME`] passed.
    Time,
    /// The tab left [`UNSENT_MAX`] unread, or the old lines for
    /// [`KEEP_TIME`].
    Slow,
    /// admind is stopping.
    Stopped,
    /// The followed container stopped.
    ContainerStopped,
    /// The followed container was removed.
    ContainerRemoved,
    /// The command ended by itself, though nothing it follows did.
    Failed,
    /// The tab went: no one is told.
    Gone,
}

impl Why {
    /// The word the `ended` event says.
    pub fn word(self) -> &'static str {
        match self {
            Why::Locked => "locked",
            Why::UnlockEnded => "unlock-ended",
            Why::SessionEnded => "session-ended",
            Why::Replaced => "replaced",
            Why::Time => "time",
            Why::Slow => "slow",
            Why::Stopped => "stopped",
            Why::ContainerStopped => "container-stopped",
            Why::ContainerRemoved => "container-removed",
            Why::Failed => "failed",
            Why::Gone => "gone",
        }
    }
}

/// What ends a follow from outside its task: the reason, then a wake.
#[derive(Default)]
pub struct Stop {
    why: Cell<Option<Why>>,
    notify: Notify,
}

impl Stop {
    /// Ends the follow for `why`, unless it was ended already.
    fn end(&self, why: Why) {
        if self.why.get().is_none() {
            self.why.set(Some(why));
        }
        self.notify.notify_one();
    }
}

/// What a session has one follow of at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Subject {
    /// The log.
    Log,
    /// Containers of the person, or the machine's: the page's list shows
    /// both at once.
    Containers(Owner),
}

impl Subject {
    /// What `what` is a follow of.
    pub fn of(what: &What) -> Subject {
        match what {
            What::Log { .. } => Subject::Log,
            What::Containers(asked) => Subject::Containers(asked.owner),
        }
    }
}

/// A follow that runs: its number, whether it runs as an administrator, and
/// what ends it.
struct Running {
    id: u64,
    elevated: bool,
    stop: Rc<Stop>,
}

/// The follows that run, by their session's cookie and what each is of.
#[derive(Default)]
pub struct Follows {
    running: HashMap<(String, Subject), Running>,
    next: u64,
}

impl Follows {
    /// Takes a place for a follow of `what` for the session `cookie`, whose
    /// follow of that kind before, if it had one, ends as replaced. None
    /// when [`FOLLOWS_MAX`] others run.
    pub fn begin(&mut self, cookie: &str, what: &What) -> Option<(u64, Rc<Stop>)> {
        let key = (cookie.to_string(), Subject::of(what));
        if !self.running.contains_key(&key) && self.running.len() >= FOLLOWS_MAX {
            return None;
        }
        self.next += 1;
        let stop = Rc::new(Stop::default());
        let running = Running { id: self.next, elevated: what.elevated(), stop: Rc::clone(&stop) };
        if let Some(before) = self.running.insert(key, running) {
            before.stop.end(Why::Replaced);
        }
        Some((self.next, stop))
    }

    /// Gives back the place of the follow `id`, if it still has it.
    pub fn end(&mut self, id: u64) {
        self.running.retain(|_, running| running.id != id);
    }

    /// Ends the session `cookie`'s follows that run as an administrator as
    /// locked, before authd locks the session and so ends their commands:
    /// each then tells the lock, not that its command ended. A follow of
    /// what is the signed-in person's own goes on.
    pub fn lock(&mut self, cookie: &str) {
        for ((of, _), running) in &self.running {
            if of == cookie && running.elevated {
                running.stop.end(Why::Locked);
            }
        }
    }

    /// Ends every follow, as admind stops.
    pub fn stop_all(&mut self) {
        for running in self.running.values() {
            running.stop.end(Why::Stopped);
        }
    }
}

/// What the tab has not taken yet.
#[derive(Default)]
struct Unsent {
    /// How many bytes.
    bytes: AtomicUsize,
    /// Told each time it takes some.
    taken: Notify,
}

/// The body of the answer: what the follow's task sends, with a count of
/// the bytes it holds that the tab has not taken.
pub struct Followed {
    receiver: mpsc::Receiver<Bytes>,
    unsent: Arc<Unsent>,
}

impl http_body::Body for Followed {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut task::Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let polled = self.receiver.poll_recv(cx);
        if let Poll::Ready(Some(bytes)) = &polled {
            self.unsent.bytes.fetch_sub(bytes.len(), Ordering::Relaxed);
            self.unsent.taken.notify_one();
        }
        polled.map(|sent| sent.map(|bytes| Ok(Frame::data(bytes))))
    }
}

/// What the task sends to the tab through.
struct Tab {
    sender: mpsc::Sender<Bytes>,
    unsent: Arc<Unsent>,
}

impl Tab {
    /// A tab's body and what sends to it.
    fn new() -> (Tab, Followed) {
        let (sender, receiver) = mpsc::channel(QUEUED_MAX + LAST);
        let unsent = Arc::new(Unsent::default());
        (Tab { sender, unsent: Arc::clone(&unsent) }, Followed { receiver, unsent })
    }

    /// Whether the tab has left half of what it may unread, which is when an
    /// old line waits: the longest line still fits in the other half.
    fn is_behind(&self) -> bool {
        self.unsent.bytes.load(Ordering::Relaxed) > UNSENT_MAX / 2
            || self.sender.capacity() < QUEUED_MAX / 2
    }

    /// Queues `event` for the tab, without waiting: Err when the tab has
    /// gone, or has left too much unread.
    fn tell(&self, event: Bytes) -> Result<(), Why> {
        let size = event.len();
        let unread = self.unsent.bytes.load(Ordering::Relaxed);
        if unread + size > UNSENT_MAX || self.sender.capacity() <= LAST {
            return Err(Why::Slow);
        }
        self.unsent.bytes.fetch_add(size, Ordering::Relaxed);
        self.sender.try_send(event).map_err(|err| {
            self.unsent.bytes.fetch_sub(size, Ordering::Relaxed);
            match err {
                mpsc::error::TrySendError::Full(_) => Why::Slow,
                mpsc::error::TrySendError::Closed(_) => Why::Gone,
            }
        })
    }

    /// Queues one of the [`LAST`] events, past the bound on what is unread:
    /// it is small, and the stream closes after it.
    fn tell_last(&self, event: Bytes) {
        self.unsent.bytes.fetch_add(event.len(), Ordering::Relaxed);
        if self.sender.try_send(event).is_err() {
            // A tab that has gone is not told; the stream ends.
        }
    }
}

/// The `command` event: the command the follow runs, as a person types it.
pub fn command_event(shown: &str) -> Bytes {
    Bytes::from(format!("event: command\ndata: {}\n\n", json!({ "shown": shown })))
}

/// What a line of a command's output is to its follow.
#[derive(Debug, PartialEq, Eq)]
enum Read {
    /// An event for the tab. One that is `counted`, as a record of the log
    /// or a line of a container's is, may be skipped when many come at once.
    Event { event: Bytes, counted: bool },
    /// The command says that what it follows has ended.
    Ended(Why),
    /// Nothing the tab is told: it does not read as what the command prints.
    Nothing,
}

/// Reads `line` of the output of the command that a follow of `subject` runs.
/// What the tab is told is the line's JSON written again, so that it is one
/// line, whatever spaces it had.
fn read_line(subject: Subject, line: &[u8]) -> Read {
    let Ok(value) = serde_json::from_slice::<Value>(line) else { return Read::Nothing };
    let event = |name: &str, counted| Read::Event {
        event: Bytes::from(format!("event: {name}\ndata: {value}\n\n")),
        counted,
    };
    match subject {
        Subject::Log => event("record", true),
        Subject::Containers(_) => match value["kind"].as_str() {
            Some("stats") => event("stats", false),
            Some("line") => event("line", true),
            Some("ended") if value["why"] == "removed" => Read::Ended(Why::ContainerRemoved),
            Some("ended") => Read::Ended(Why::ContainerStopped),
            _ => Read::Nothing,
        },
    }
}

/// The `skipped` event: `count` records or lines were not sent.
fn skipped_event(count: u64) -> Bytes {
    Bytes::from(format!("event: skipped\ndata: {}\n\n", json!({ "count": count })))
}

/// The `ended` event, with the command's last line of errors when it
/// failed.
fn ended_event(why: Why, error: &str) -> Bytes {
    let data = if why == Why::Failed {
        json!({ "why": why.word(), "error": error })
    } else {
        json!({ "why": why.word() })
    };
    Bytes::from(format!("event: ended\ndata: {data}\n\n"))
}

/// A pipe: its read end, which admind keeps and reads without blocking,
/// and its write end, which authd gives the command.
fn pipe() -> io::Result<(pipe::Receiver, OwnedFd)> {
    let (read, write) = fd::pipe()?;
    fd::set_nonblocking(&read, true)?;
    Ok((pipe::Receiver::from_owned_fd_unchecked(read)?, write))
}

/// What a follow is: whose, what it runs, and what it reads.
pub struct Asked {
    /// The session's cookie, which admind knows it by.
    pub cookie: String,
    /// The session's ID at authd.
    pub authd: String,
    /// What it follows.
    pub what: What,
    /// The command, as a person types it.
    pub shown: String,
}

/// Starts the follow `asked`, in the place `id` that [`Follows::begin`]
/// gave with `stop`: authd starts its command on two new pipes, and a task reads
/// them and tells the tab. Answers the tab's body.
///
/// # Errors
///
/// ADM-121 when a pipe cannot be opened, ADM-111 when authd does not
/// answer, and authd's refusal, which may carry an ID of the console's
/// (ADM-106, ADM-122, ADM-125, ADM-134). The place is given back.
///
/// # Panics
///
/// Outside a `LocalSet`.
pub async fn start(
    shared: &Rc<Shared>,
    asked: Asked,
    id: u64,
    stop: Rc<Stop>,
) -> Result<Followed, Failure> {
    let started = async {
        let failed =
            |err: io::Error| Failure::new(Kind::Internal, format!("cannot open a pipe: {err}"));
        let (output, output_end) = pipe().map_err(failed)?;
        let (errors, errors_end) = pipe().map_err(failed)?;
        let fds = [output_end.as_fd(), errors_end.as_fd()];
        let request = Console::Follow { session: asked.authd.clone(), what: asked.what.clone() };
        let (answer, _) = authd::ask(&shared.authd, request, &fds)
            .await
            .map_err(|why| Failure::new(Kind::AuthdSilent, why))?;
        // The command holds the write ends now, if it started; the reads end when
        // it does.
        drop((output_end, errors_end));
        match answer {
            Answer::Done(text) => {
                let process = text.trim().parse::<i32>().map_err(|_| {
                    Failure::new(Kind::AuthdSilent, "authd answered a process that does not read")
                })?;
                Ok((process, output, errors))
            }
            Answer::Refused(why) => Err(errors::refusal(Attempt::Other, &why)),
        }
    };
    let (process, output, errors) = match started.await {
        Ok(started) => started,
        Err(why) => {
            shared.follows.borrow_mut().end(id);
            return Err(why);
        }
    };
    let (tab, body) = Tab::new();
    let subject = Subject::of(&asked.what);
    let reading = Reading { shared: Rc::clone(shared), asked, subject, id, stop, process, tab };
    tokio::task::spawn_local(reading.run(output, errors));
    Ok(body)
}

/// A follow's task.
struct Reading {
    shared: Rc<Shared>,
    asked: Asked,
    subject: Subject,
    id: u64,
    stop: Rc<Stop>,
    process: i32,
    tab: Tab,
}

/// How many records were sent in the second that began at `began`, how many
/// were skipped and not told yet, and how many old lines are still to come.
struct Second {
    began: Instant,
    sent: u32,
    skipped: u64,
    old: u32,
}

impl Second {
    /// The first second of a follow of `what`, whose command prints the old
    /// lines it was asked for before the lines that are written after.
    fn first(what: &What) -> Second {
        let old = match what {
            What::Containers(asked) if asked.logs => asked.lines,
            _ => 0,
        };
        Second { began: Instant::now(), sent: 0, skipped: 0, old }
    }

    /// Whether a record that came at `now` is sent: an old line is, and the
    /// second begins after the last of them, and again once it has passed.
    fn take(&mut self, now: Instant) -> bool {
        if self.old > 0 {
            self.old -= 1;
            self.began = now;
            return true;
        }
        if now.duration_since(self.began) >= Duration::from_secs(1) {
            (self.began, self.sent) = (now, 0);
        }
        if self.sent < PER_SECOND {
            self.sent += 1;
            true
        } else {
            self.skipped += 1;
            false
        }
    }
}

/// What woke a follow's task.
enum Woke {
    /// Something ended it from outside, as its [`Stop`] says.
    Stopped,
    /// The tab went.
    Gone,
    /// The session's state may have changed, or its unlock run out, or a tab
    /// that was behind took something.
    Look,
    /// admind is stopping.
    Stopping,
    /// [`FOLLOW_TIME`] passed.
    Time,
    /// The second whose records were counted has passed.
    Count,
    /// The stream has said nothing for [`KEEP_TIME`].
    Keep,
    /// A line of the command's output was read, or its end.
    Read(io::Result<bool>),
}

impl Reading {
    /// Why the session's state ends the follow now, if it does.
    fn session_ends_it(&self) -> Option<Why> {
        let until = self.shared.with_session(&self.asked.cookie, |session| session.unlocked_until);
        match until {
            None => Some(Why::SessionEnded),
            Some(_) if !self.asked.what.elevated() => None,
            Some(None) => Some(Why::Locked),
            Some(Some(until)) => (until <= unix_now()).then_some(Why::UnlockEnded),
        }
    }

    /// When the session's unlock runs out, for a follow that runs as an
    /// administrator.
    fn unlock_ends(&self) -> Option<Instant> {
        if !self.asked.what.elevated() {
            return None;
        }
        let until = self.shared.with_session(&self.asked.cookie, |s| s.unlocked_until)??;
        let left = u64::try_from(until.saturating_sub(unix_now())).unwrap_or(0);
        Some(Instant::now() + Duration::from_secs(left))
    }

    /// Reads the command's lines from `output` and tells the tab, until the
    /// follow ends; then tells why, and ends the command if it runs.
    async fn run(self, output: pipe::Receiver, errors: pipe::Receiver) {
        let last_error = tokio::task::spawn_local(last_line(errors));
        let mut second = Second::first(&self.asked.what);
        let why = self.follow(output, &mut second).await;
        let error = if why == Why::Failed {
            last_error.await.unwrap_or_default()
        } else {
            last_error.abort();
            String::new()
        };
        if why != Why::Gone {
            if second.skipped > 0 {
                self.tab.tell_last(skipped_event(second.skipped));
            }
            self.tab.tell_last(ended_event(why, &error));
        }
        // The command ended by itself, or authd ends it: the session ended
        // or locked. Else authd ends it now, one that says its container has
        // ended too, which it has nothing more to say after.
        if !matches!(why, Why::Failed | Why::SessionEnded | Why::Locked | Why::UnlockEnded) {
            let end =
                Console::FollowEnd { session: self.asked.authd.clone(), process: self.process };
            if let Err(why) = authd::ask(&self.shared.authd, end, &[]).await {
                super::log(4, &format!("a follow was not ended: {why}"));
            }
        }
        self.shared.follows.borrow_mut().end(self.id);
    }

    /// Tells the tab each line until the follow ends, and says why. What
    /// was skipped and not told is left in `second`.
    async fn follow(&self, output: pipe::Receiver, second: &mut Second) -> Why {
        if let Err(why) = self.tab.tell(command_event(&self.asked.shown)) {
            return why;
        }
        let mut changes = self.shared.changes.subscribe();
        let mut reader = BufReader::new(output);
        let mut line = Vec::new();
        let mut cut = false;
        let ends = Instant::now() + FOLLOW_TIME;
        let mut told = Instant::now();
        loop {
            if let Some(why) = self.session_ends_it() {
                return why;
            }
            if let Some(why) = self.stop.why.get() {
                return why;
            }
            let unlock_ends = self.unlock_ends().unwrap_or(ends);
            let count_due = second.began + Duration::from_secs(1);
            let counting = second.skipped > 0;
            // The old lines come as fast as the command reads them, which may
            // be faster than the tab does: they wait in the command's pipe.
            let behind = second.old > 0 && self.tab.is_behind();
            let woke = {
                let mut stopped = pin!(self.stop.notify.notified());
                let mut gone = pin!(self.tab.sender.closed());
                let mut changed = pin!(changes.changed());
                let mut time = pin!(sleep_until(ends));
                let mut unlock = pin!(sleep_until(unlock_ends));
                let mut count = pin!(sleep_until(count_due));
                let mut keep = pin!(sleep_until(told + KEEP_TIME));
                let mut taken = pin!(self.tab.unsent.taken.notified());
                let mut read = pin!(next_line(&mut reader, &mut line, &mut cut));
                // In this order, so that an end comes before a record, and
                // the count of a second before the next second's records.
                poll_fn(|cx| {
                    if stopped.as_mut().poll(cx).is_ready() {
                        return Poll::Ready(Woke::Stopped);
                    }
                    if gone.as_mut().poll(cx).is_ready() {
                        return Poll::Ready(Woke::Gone);
                    }
                    if let Poll::Ready(changed) = changed.as_mut().poll(cx) {
                        // Every sender has gone: admind is stopping.
                        return Poll::Ready(if changed.is_ok() {
                            Woke::Look
                        } else {
                            Woke::Stopping
                        });
                    }
                    if time.as_mut().poll(cx).is_ready() {
                        return Poll::Ready(Woke::Time);
                    }
                    if unlock.as_mut().poll(cx).is_ready() {
                        return Poll::Ready(Woke::Look);
                    }
                    if counting && count.as_mut().poll(cx).is_ready() {
                        return Poll::Ready(Woke::Count);
                    }
                    if keep.as_mut().poll(cx).is_ready() {
                        return Poll::Ready(Woke::Keep);
                    }
                    if behind {
                        return taken.as_mut().poll(cx).map(|()| Woke::Look);
                    }
                    read.as_mut().poll(cx).map(Woke::Read)
                })
                .await
            };
            match woke {
                Woke::Stopped | Woke::Look => {}
                Woke::Gone => return Why::Gone,
                Woke::Stopping => return Why::Stopped,
                Woke::Time => return Why::Time,
                Woke::Count => {
                    if let Err(why) = self.tab.tell(skipped_event(second.skipped)) {
                        return why;
                    }
                    told = Instant::now();
                    (second.began, second.sent, second.skipped) = (told, 0, 0);
                }
                Woke::Keep if behind => return Why::Slow,
                Woke::Keep => {
                    if let Err(why) = self.tab.tell(Bytes::from_static(b": keep\n\n")) {
                        return why;
                    }
                    told = Instant::now();
                }
                Woke::Read(Ok(true)) => {
                    let read = read_line(self.subject, &line);
                    line.clear();
                    let (event, counted) = match read {
                        Read::Event { event, counted } => (event, counted),
                        Read::Ended(why) => return why,
                        Read::Nothing => continue,
                    };
                    if !counted || second.take(Instant::now()) {
                        if let Err(why) = self.tab.tell(event) {
                            return why;
                        }
                        told = Instant::now();
                    }
                }
                // The command ended: by itself, or authd ended it, as the
                // session's state or the stop says.
                Woke::Read(Ok(false) | Err(_)) => {
                    tokio::task::yield_now().await;
                    return self
                        .session_ends_it()
                        .or_else(|| self.stop.why.get())
                        .unwrap_or(Why::Failed);
                }
            }
        }
    }
}

/// Reads the next line of `reader` into `line`, without its newline: true
/// for a line, false at the end. A line longer than [`LINE_MAX`] is
/// skipped up to its newline, and `cut` says that one is being skipped.
/// What was read stays in `line` and `cut` when the read is given up, so
/// that the next goes on from there.
async fn next_line(
    reader: &mut (impl AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
    cut: &mut bool,
) -> io::Result<bool> {
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            // A last line with no newline is not a whole one.
            return Ok(false);
        }
        let (taken, ended) = match available.iter().position(|&byte| byte == b'\n') {
            Some(at) => (at + 1, true),
            None => (available.len(), false),
        };
        let part = &available[..if ended { taken - 1 } else { taken }];
        if !*cut {
            if line.len() + part.len() > LINE_MAX {
                *cut = true;
                line.clear();
            } else {
                line.extend_from_slice(part);
            }
        }
        reader.consume(taken);
        if ended {
            let whole = !std::mem::take(cut);
            if whole {
                return Ok(true);
            }
        }
    }
}

/// The last line `errors` says before it ends, at most [`ERROR_MAX`]
/// bytes of it.
async fn last_line(errors: pipe::Receiver) -> String {
    let mut reader = BufReader::new(errors);
    let mut line = Vec::new();
    let mut last = Vec::new();
    let mut cut = false;
    while let Ok(true) = next_line(&mut reader, &mut line, &mut cut).await {
        if !line.iter().all(u8::is_ascii_whitespace) {
            last = std::mem::take(&mut line);
        }
        line.clear();
    }
    if !line.is_empty() {
        last = line;
    }
    last.truncate(ERROR_MAX);
    String::from_utf8_lossy(&last).trim().to_string()
}

#[cfg(test)]
mod tests {
    use accounts::console::{Containers, Filter};

    use super::*;

    /// The log, whole or the person's own.
    fn log(all: bool) -> What {
        What::Log { all, filter: Filter::default() }
    }

    /// What `owner`'s containers use.
    fn containers(owner: Owner) -> What {
        What::Containers(Containers { owner, name: None, stats: true, logs: false, lines: 0 })
    }

    /// The event `text`.
    fn event(text: &'static str, counted: bool) -> Read {
        Read::Event { event: Bytes::from_static(text.as_bytes()), counted }
    }

    #[test]
    fn a_session_has_one_follow_of_each_subject_and_admind_sixteen() {
        let mut follows = Follows::default();
        let (first, stop) = follows.begin("a", &log(true)).unwrap();
        let (second, _) = follows.begin("a", &log(false)).unwrap();
        assert_ne!(first, second);
        assert_eq!(stop.why.get(), Some(Why::Replaced));
        assert_eq!(follows.running.len(), 1);
        // The first's end does not take the second's place.
        follows.end(first);
        assert_eq!(follows.running.len(), 1);
        // Its containers and the machine's are followed beside the log.
        let (_, mine) = follows.begin("a", &containers(Owner::Mine)).unwrap();
        let (_, machine) = follows.begin("a", &containers(Owner::Machine)).unwrap();
        assert_eq!((mine.why.get(), machine.why.get()), (None, None));
        for name in 3..FOLLOWS_MAX {
            assert!(follows.begin(&name.to_string(), &log(true)).is_some(), "{name}");
        }
        assert_eq!(follows.running.len(), FOLLOWS_MAX);
        assert!(follows.begin("i", &log(true)).is_none());
        assert!(follows.begin("3", &containers(Owner::Mine)).is_none());
        // One that a session has already may begin again.
        assert!(follows.begin("3", &log(true)).is_some());
        follows.end(second);
        assert!(follows.begin("i", &log(true)).is_some());
        let stops: Vec<Rc<Stop>> =
            follows.running.values().map(|running| Rc::clone(&running.stop)).collect();
        follows.stop_all();
        assert!(stops.iter().all(|stop| stop.why.get() == Some(Why::Stopped)));
    }

    #[test]
    fn a_lock_ends_only_what_a_session_follows_as_an_administrator() {
        let mut follows = Follows::default();
        let (_, all) = follows.begin("a", &log(true)).unwrap();
        let (_, machine) = follows.begin("a", &containers(Owner::Machine)).unwrap();
        let (_, mine) = follows.begin("a", &containers(Owner::Mine)).unwrap();
        let (_, own) = follows.begin("b", &log(false)).unwrap();
        let (_, other) = follows.begin("c", &log(true)).unwrap();
        follows.lock("a");
        follows.lock("b");
        follows.lock("d");
        assert_eq!((all.why.get(), machine.why.get()), (Some(Why::Locked), Some(Why::Locked)));
        assert_eq!((mine.why.get(), own.why.get(), other.why.get()), (None, None, None));
        // The place is given back when the follow's task ends.
        assert_eq!(follows.running.len(), 5);
    }

    #[test]
    fn a_stop_keeps_its_first_reason() {
        let stop = Stop::default();
        stop.end(Why::Replaced);
        stop.end(Why::Stopped);
        assert_eq!(stop.why.get(), Some(Why::Replaced));
    }

    #[test]
    fn each_event_is_one_event_of_one_data_line() {
        assert_eq!(
            command_event("elevate log --output json"),
            Bytes::from("event: command\ndata: {\"shown\":\"elevate log --output json\"}\n\n")
        );
        // A record spread over a line's spaces is written again whole.
        let line = b"{ \"text\": \"a\\nevent: x\",\r\t\"level\": 3 }";
        assert_eq!(
            read_line(Subject::Log, line),
            event("event: record\ndata: {\"level\":3,\"text\":\"a\\nevent: x\"}\n\n", true)
        );
        assert_eq!(read_line(Subject::Log, b"not json"), Read::Nothing);
        assert_eq!(read_line(Subject::Log, b""), Read::Nothing);
        assert_eq!(skipped_event(7), Bytes::from("event: skipped\ndata: {\"count\":7}\n\n"));
        assert_eq!(
            ended_event(Why::Failed, "log: logd is not running"),
            Bytes::from(
                "event: ended\ndata: {\"error\":\"log: logd is not running\",\"why\":\"failed\"}\n\n"
            )
        );
        assert_eq!(
            ended_event(Why::UnlockEnded, "ignored"),
            Bytes::from("event: ended\ndata: {\"why\":\"unlock-ended\"}\n\n")
        );
    }

    #[test]
    fn a_line_of_a_containers_follow_is_an_event_of_its_kind_or_its_end() {
        let read = |line: &str| read_line(Subject::Containers(Owner::Mine), line.as_bytes());
        assert_eq!(
            read(r#"{"kind":"stats","at":"t","rows":[]}"#),
            event("event: stats\ndata: {\"at\":\"t\",\"kind\":\"stats\",\"rows\":[]}\n\n", false)
        );
        // What a container writes is text, whatever it says.
        assert_eq!(
            read(r#"{"kind":"line","text":"{\"kind\":\"ended\"}"}"#),
            event(
                "event: line\ndata: {\"kind\":\"line\",\"text\":\"{\\\"kind\\\":\\\"ended\\\"}\"}\n\n",
                true
            )
        );
        assert_eq!(read(r#"{"kind":"ended","why":"stopped"}"#), Read::Ended(Why::ContainerStopped));
        assert_eq!(read(r#"{"kind":"ended","why":"removed"}"#), Read::Ended(Why::ContainerRemoved));
        for other in ["{}", "[]", "3", r#"{"kind":"command","shown":"x"}"#] {
            assert_eq!(read(other), Read::Nothing, "{other}");
        }
    }

    #[test]
    fn a_hundred_records_go_each_second_and_the_rest_are_counted() {
        let start = Instant::now();
        let mut second = Second::first(&log(true));
        second.began = start;
        let sent = (0..150).filter(|_| second.take(start)).count();
        assert_eq!((sent, second.skipped), (100, 50));
        assert!(second.take(start + Duration::from_secs(1)));
        assert_eq!((second.sent, second.skipped), (1, 50));
    }

    #[test]
    fn the_old_lines_asked_for_are_not_among_the_hundred_of_a_second() {
        let asked = |logs| Containers {
            owner: Owner::Mine,
            name: Some("web".into()),
            stats: true,
            logs,
            lines: 200,
        };
        let mut second = Second::first(&What::Containers(asked(true)));
        let start = second.began;
        let sent = (0..350).filter(|_| second.take(start)).count();
        assert_eq!((sent, second.old, second.skipped), (300, 0, 50));
        // A follow that shows no log has none to come.
        assert_eq!(Second::first(&What::Containers(asked(false))).old, 0);
    }

    #[test]
    fn lines_are_read_whole_and_one_too_long_is_skipped() {
        let long = vec![b'x'; LINE_MAX + 1];
        let mut text = b"{\"a\":1}\n".to_vec();
        text.extend_from_slice(&long);
        text.extend_from_slice(b"\n{\"b\":2}\npartial");
        // A small buffer, so that lines come in pieces.
        let mut reader = BufReader::with_capacity(7, text.as_slice());
        let mut line = Vec::new();
        let mut cut = false;
        let mut lines = Vec::new();
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        runtime.block_on(async {
            while next_line(&mut reader, &mut line, &mut cut).await.unwrap() {
                lines.push(String::from_utf8(std::mem::take(&mut line)).unwrap());
            }
        });
        assert_eq!(lines, ["{\"a\":1}", "{\"b\":2}"]);
    }

    #[test]
    fn a_tab_that_leaves_too_much_unread_is_slow_and_one_that_went_is_gone() {
        let (tab, body) = Tab::new();
        let big = Bytes::from(vec![b'x'; UNSENT_MAX / 2]);
        assert_eq!(tab.tell(big.clone()), Ok(()));
        assert_eq!(tab.tell(big.clone()), Ok(()));
        assert_eq!(tab.tell(Bytes::from_static(b"x")), Err(Why::Slow));
        drop(body);
        // Many small ones too, and there is room for the last two.
        let (tab, body) = Tab::new();
        let sent = (0..).take_while(|_| tab.tell(Bytes::from_static(b"x")).is_ok()).count();
        assert_eq!(sent, QUEUED_MAX);
        assert_eq!(tab.sender.capacity(), LAST);
        drop(body);
        let (tab, body) = Tab::new();
        drop(body);
        assert_eq!(tab.tell(Bytes::from_static(b"x")), Err(Why::Gone));
        assert_eq!(tab.unsent.bytes.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn every_reason_has_its_word() {
        let words: Vec<&str> = [
            Why::Locked,
            Why::UnlockEnded,
            Why::SessionEnded,
            Why::Replaced,
            Why::Time,
            Why::Slow,
            Why::Stopped,
            Why::Failed,
        ]
        .map(Why::word)
        .to_vec();
        assert_eq!(
            words,
            [
                "locked",
                "unlock-ended",
                "session-ended",
                "replaced",
                "time",
                "slow",
                "stopped",
                "failed"
            ]
        );
    }
}
