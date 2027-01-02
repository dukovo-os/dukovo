// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Waits for an app's requests and for its children, in one thread.
//!
//! A caller asks, waits for a place if as many children run as may, has its
//! child, and is let go once the child's domain is empty. Each of these has
//! its time ([`Times`]), and none of them makes another caller wait: nothing
//! here blocks but the one poll.
//!
//! A child ends in the same way whatever the cause (its first process ended,
//! its caller is gone, its time is over, the app's runner is gone): what is in
//! its domain is asked to end, and what is left after a while is stopped. A
//! caller that waits for long after its child has ended waits for what that
//! left behind: `ps` shows it in the domain `less-N/K`.

use std::fs::File;
use std::io::{self, ErrorKind, Write as _};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};

use serde::Deserialize;
use sysapi::less::{
    Answer, Ended, FOLDERS_MOST, LINE_MOST, Refused, SIGNAL_LINE_MOST, Signal, Why,
};
use sysapi::poll::{self, PollFd};
use sysapi::signal::Caught;

use super::{Given, Line, Over, Plan, STREAMS};

/// How many children an app has at once.
const CHILDREN_MOST: usize = 16;

/// How many callers are heard out at once beside those that have a child. The
/// next ones wait at the socket: so many descriptors are held, and no more.
const ASKING_MOST: usize = 16;

/// How long each thing is waited for.
#[derive(Clone, Copy, Debug)]
pub(super) struct Times {
    /// A caller's request, from its connection on.
    pub(super) request: Duration,
    /// A place among the children.
    pub(super) place: Duration,
    /// A child's end, once it was asked to end.
    pub(super) end: Duration,
    /// Between two looks at whether a domain is empty.
    pub(super) look: Duration,
}

impl Default for Times {
    fn default() -> Times {
        Times {
            request: Duration::from_secs(5),
            place: Duration::from_secs(5),
            end: Duration::from_secs(2),
            // A caller waits for the last look, after a program that may have
            // run for a few milliseconds.
            look: Duration::from_millis(5),
        }
    }
}

/// What starts children and ends them: the kernel, and in a test what plays
/// it.
pub(super) trait Children {
    type Child;

    /// Starts one.
    fn start(&mut self, plan: &Plan, given: Given) -> Result<Self::Child, Refused>;
    /// Sends its first process a signal, if that has not ended.
    fn signal(&mut self, child: &Self::Child, signal: Signal);
    /// How its first process ended, once it has.
    fn ended(&mut self, child: &mut Self::Child) -> Option<Ended>;
    /// Asks all that runs in its domain to end.
    fn end(&mut self, child: &Self::Child);
    /// Stops all that runs in its domain.
    fn stop(&mut self, child: &Self::Child);
    /// Whether nothing runs in its domain.
    fn is_empty(&mut self, child: &Self::Child) -> bool;
    /// Whether all of them would end with this process if it were killed.
    fn are_kept(&mut self) -> bool;
}

/// What is listened to beside the callers.
pub(super) struct Ends<'a> {
    /// Closes when the app's runner has ended.
    pub(super) runner: BorrowedFd<'a>,
    /// Has something to read when a child's first process may have ended.
    pub(super) woken: BorrowedFd<'a>,
    /// The null device's number.
    pub(super) null: u64,
}

/// A signal that a caller asks for.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sent {
    signal: Word,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Word {
    Interrupt,
    End,
    Kill,
}

/// How far a caller is.
enum Stage<K> {
    /// It is to send its request until then.
    Asks(Instant),
    /// It waits for a place until then.
    Waits(Box<(Plan, Given)>, Instant),
    /// Its child's first process runs, and may until then.
    Runs(K, Option<Instant>),
    /// Its child was asked to end, and is stopped then if it has not. Its
    /// first process is `waited` for once that has ended.
    Ends { child: K, stop: Instant, waited: bool },
    /// Nothing is left to do for it.
    Done,
}

struct Caller<K> {
    /// None once it has hung up.
    connection: Option<UnixStream>,
    line: Line,
    stage: Stage<K>,
    out_of_time: bool,
}

impl<K> Caller<K> {
    /// Says `answer`. A caller that does not read what it is told has hung up
    /// as far as anyone here knows: waiting for it would keep others waiting.
    fn tell(&mut self, answer: &Answer) {
        let line = answer.line();
        let told = self.connection.as_mut().map(|connection| connection.write(line.as_bytes()));
        if !told.is_some_and(|told| told.is_ok_and(|written| written == line.len())) {
            self.connection = None;
        }
    }

    fn refuse(&mut self, refused: Refused) {
        self.tell(&Answer::Refused(refused));
        self.stage = Stage::Done;
    }

    /// When something is due for it.
    fn due(&self) -> Option<Instant> {
        match self.stage {
            // To be let go, or to have its child end, at once.
            Stage::Asks(_) | Stage::Waits(..) | Stage::Runs(..) if self.connection.is_none() => {
                Some(Instant::now())
            }
            Stage::Asks(until) | Stage::Waits(_, until) => Some(until),
            Stage::Runs(_, until) => until,
            Stage::Ends { stop, .. } => Some(stop),
            Stage::Done => None,
        }
    }
}

/// Serves the callers at `listener`, which does not block, until the app's
/// runner has ended and no child is left.
///
/// # Errors
///
/// When nothing can be waited for or taken, or what would end the children of
/// this process is gone itself. What runs then ends with this process.
pub(super) fn serve<C: Children>(
    listener: &UnixListener,
    ends: &Ends<'_>,
    children: &mut C,
    times: &Times,
) -> io::Result<()> {
    let mut callers: Vec<Caller<C::Child>> = Vec::new();
    let mut over = false;
    while !over || !callers.is_empty() {
        let asking =
            callers.iter().filter(|c| matches!(c.stage, Stage::Asks(_) | Stage::Waits(..)));
        let takes = !over && asking.count() < ASKING_MOST;
        let heard = wait(listener, ends, &callers, (takes, over), times.look)?;
        if heard.runner {
            over = true;
            for caller in &mut callers {
                caller.connection = None;
            }
        }
        if heard.woken {
            // Which of them ended is asked of each below.
            let _ = sysapi::fd::read(ends.woken, &mut [0; 64]);
            if !children.are_kept() {
                return Err(io::Error::other("what ends the children was killed"));
            }
        }
        let now = Instant::now();
        for (caller, said) in callers.iter_mut().zip(heard.callers) {
            if said {
                hear(caller, children, ends.null, now + times.place);
            }
            go_on(caller, children, now, times);
        }
        give_places(&mut callers, children);
        callers.retain(|caller| !matches!(caller.stage, Stage::Done));
        if heard.listener {
            match listener.accept() {
                Ok((connection, _)) => {
                    connection.set_nonblocking(true)?;
                    callers.push(Caller {
                        connection: Some(connection),
                        line: Line::default(),
                        stage: Stage::Asks(now + times.request),
                        out_of_time: false,
                    });
                }
                // It hung up before it was taken.
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock
                            | ErrorKind::Interrupted
                            | ErrorKind::ConnectionAborted
                    ) => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(())
}

/// Who has something to say.
struct Heard {
    runner: bool,
    woken: bool,
    listener: bool,
    /// For each caller, in order.
    callers: Vec<bool>,
}

/// Waits until somebody has something to say, or something is due.
fn wait<K>(
    listener: &UnixListener,
    ends: &Ends<'_>,
    callers: &[Caller<K>],
    (takes, over): (bool, bool),
    look: Duration,
) -> io::Result<Heard> {
    let ending = callers.iter().any(|caller| matches!(caller.stage, Stage::Ends { .. }));
    let looks = ending.then(|| Instant::now() + look);
    let until = callers.iter().filter_map(Caller::due).chain(looks).min();
    let mut waited = vec![
        PollFd::optional((!over).then_some(ends.runner), libc::POLLIN),
        PollFd::new(ends.woken, libc::POLLIN),
        PollFd::optional(takes.then(|| listener.as_fd()), libc::POLLIN),
    ];
    let connections = callers.iter().map(|caller| caller.connection.as_ref().map(AsFd::as_fd));
    waited.extend(connections.map(|connection| PollFd::optional(connection, libc::POLLIN)));
    match poll::poll_until(&mut waited, until) {
        Ok(_) => {}
        // The handler of a child's end has written to the pipe.
        Err(error) if error.kind() == ErrorKind::Interrupted => {}
        Err(error) => return Err(error),
    }
    let mut said = waited.iter().map(|waited| waited.revents() != 0);
    let mut next = || said.next().unwrap_or(false);
    let (runner, woken, listener) = (next(), next(), next());
    Ok(Heard { runner, woken, listener, callers: said.collect() })
}

/// Reads what `caller` says. Its request has a place until `place`.
fn hear<C: Children>(caller: &mut Caller<C::Child>, children: &mut C, null: u64, place: Instant) {
    let Some(connection) = &caller.connection else { return };
    let asks = matches!(caller.stage, Stage::Asks(_));
    // One more than it may send, by which too many are told.
    let (most, keep) =
        if asks { (LINE_MOST, STREAMS + FOLDERS_MOST + 1) } else { (SIGNAL_LINE_MOST, 0) };
    let mut said = caller.line.read(connection, most, keep);
    if asks {
        return match said {
            Ok(Some(line)) => ask(caller, &line, null, place),
            Ok(None) => {}
            Err(Over::TooLong) => {
                let words = format!("the request is longer than {LINE_MOST} bytes");
                caller.refuse(Refused::new(Why::Wrong, words));
            }
            Err(Over::Gone) => caller.connection = None,
        };
    }
    // Several lines may have come at once.
    loop {
        let signal = match said {
            Ok(None) => return,
            Ok(Some(line)) => signal(&line),
            Err(_) => None,
        };
        match (&caller.stage, signal) {
            (Stage::Runs(child, _) | Stage::Ends { child, .. }, Some(signal)) => {
                children.signal(child, signal);
            }
            // It hung up, or is no caller of a child's: there is nothing else
            // to say, and nothing at all before the child runs.
            _ => {
                caller.connection = None;
                return;
            }
        }
        said = caller.line.take(most);
    }
}

/// Takes the request that `line` holds.
fn ask<K>(caller: &mut Caller<K>, line: &[u8], null: u64, place: Instant) {
    let descriptors = std::mem::take(&mut caller.line.descriptors);
    if !caller.line.bytes.is_empty() {
        return caller.refuse(Refused::new(Why::Wrong, "more than one request came"));
    }
    let request = super::read(line)
        .and_then(|request| super::plan(request, descriptors.len()))
        .and_then(|plan| Ok((plan, super::sort(descriptors, null)?)));
    match request {
        Ok(request) => caller.stage = Stage::Waits(Box::new(request), place),
        Err(refused) => caller.refuse(refused),
    }
}

/// The signal that `line` asks for, if it does.
fn signal(line: &[u8]) -> Option<Signal> {
    let sent: Sent = serde_json::from_slice(line).ok()?;
    Some(match sent.signal {
        Word::Interrupt => Signal::Interrupt,
        Word::End => Signal::End,
        Word::Kill => Signal::Kill,
    })
}

/// Does what is due for `caller` at `now`.
fn go_on<C: Children>(
    caller: &mut Caller<C::Child>,
    children: &mut C,
    now: Instant,
    times: &Times,
) {
    let gone = caller.connection.is_none();
    match std::mem::replace(&mut caller.stage, Stage::Done) {
        Stage::Asks(_) | Stage::Waits(..) if gone => {}
        Stage::Asks(until) if until <= now => {
            caller.refuse(Refused::new(Why::Wrong, "the request did not come in time"));
        }
        Stage::Waits(_, until) if until <= now => {
            let words = format!("{CHILDREN_MOST} children run already, which is as many as may");
            caller.refuse(Refused::new(Why::Busy, words));
        }
        Stage::Runs(mut child, until) => {
            let ended = children.ended(&mut child);
            caller.out_of_time = ended.is_none() && until.is_some_and(|until| until <= now);
            if ended.is_none() && !caller.out_of_time && !gone {
                caller.stage = Stage::Runs(child, until);
                return;
            }
            let waited = ended.is_some();
            if let Some(ended) = ended {
                caller.tell(&Answer::Ended(ended));
            }
            if waited && children.is_empty(&child) {
                return children.stop(&child);
            }
            children.end(&child);
            caller.stage = Stage::Ends { child, stop: now + times.end, waited };
        }
        Stage::Ends { mut child, mut stop, mut waited } => {
            if !waited && let Some(ended) = children.ended(&mut child) {
                waited = true;
                caller.tell(&Answer::Ended(Ended { out_of_time: caller.out_of_time, ..ended }));
            }
            let over = waited && children.is_empty(&child);
            if over || stop <= now {
                children.stop(&child);
                stop = now + times.end;
            }
            if !over {
                caller.stage = Stage::Ends { child, stop, waited };
            }
        }
        stage => caller.stage = stage,
    }
}

/// Starts a child for each caller that waits, the first one first, while there
/// is a place.
fn give_places<C: Children>(callers: &mut [Caller<C::Child>], children: &mut C) {
    let has_child = |c: &&Caller<C::Child>| matches!(c.stage, Stage::Runs(..) | Stage::Ends { .. });
    let mut places = CHILDREN_MOST.saturating_sub(callers.iter().filter(has_child).count());
    for caller in callers {
        if places == 0 {
            return;
        }
        if !matches!(caller.stage, Stage::Waits(..)) {
            continue;
        }
        let Stage::Waits(request, _) = std::mem::replace(&mut caller.stage, Stage::Done) else {
            continue;
        };
        let (plan, given) = *request;
        match children.start(&plan, given) {
            Ok(child) => {
                places -= 1;
                caller.stage = Stage::Runs(child, plan.time.map(|time| Instant::now() + time));
                caller.tell(&Answer::Started);
            }
            Err(refused) => caller.refuse(refused),
        }
    }
}

/// Has each end of a child's write to a pipe: the end that reads.
///
/// # Errors
///
/// When there is no pipe, or the signal cannot be caught.
pub(super) fn woken_by_children() -> io::Result<File> {
    static CHILDREN: Caught = Caught::new();
    let (read, write) = sysapi::fd::pipe()?;
    sysapi::fd::set_nonblocking(&read, true)?;
    sysapi::fd::set_nonblocking(&write, true)?;
    CHILDREN.wake_through(write)?;
    sysapi::signal::catch(libc::SIGCHLD, &CHILDREN, libc::SA_RESTART | libc::SA_NOCLDSTOP)?;
    Ok(OwnedFd::into(read))
}
