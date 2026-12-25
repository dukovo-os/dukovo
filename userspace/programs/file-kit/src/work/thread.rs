// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thread that keeps the connection to docd.
//!
//! It begins with the first request and sleeps in poll(2) whenever nothing
//! is said. It connects when something is asked, which starts docd if none
//! runs. A connection that ends takes with it what was asked on it, and
//! each asker is told so. The list of jobs and what can be undone are
//! followed, not asked once: they are asked again on the next connection.
//! That is tried at once, but where docd is not reached, or ends soon after
//! it was, ever more seldom, until somebody asks for something.
//!
//! docd takes [`OPEN_MAX`] requests at a time; further ones wait here for a
//! place.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::ops::Range;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use file_work::ask::{Answer, Answered, Ask, Asked, Hello, OPEN_MAX, Row, State, VERSION};
use file_work::lines::{self, LINE_MAX};
use sysapi::poll::{PollFd, poll};

use super::Failure;
use super::client::{Queue, Request, Sink, locked};
use crate::bell::Bell;
use crate::work::JobsNews;

/// The wait before the second try to connect, which doubles from try to try.
const FIRST_WAIT: Duration = Duration::from_millis(250);
/// The longest wait between two tries.
const LONGEST_WAIT: Duration = Duration::from_mins(1);
/// A docd that was there for so long is no broken one, and the next is
/// there at once.
const SOUND_AFTER: Duration = Duration::from_secs(10);
/// How many times in a row it is tried to reach docd before those who asked
/// are told that it is not there.
const TRIES: u32 = 4;
/// How many bytes are made ready for docd ahead of what it took.
const AHEAD: usize = 256 << 10;

/// A connection to docd.
struct Link {
    stream: UnixStream,
    /// What docd is to read, and how much of it it took.
    out: Vec<u8>,
    taken: usize,
    /// What docd said, and how much of it was heard.
    said: Vec<u8>,
    heard: usize,
    /// Since when docd said that it knows these words.
    greeted: Option<Instant>,
}

/// The thread and what only it knows.
pub(super) struct Thread {
    socket: PathBuf,
    queue: Arc<Mutex<Queue>>,
    bell: Arc<Bell>,
    /// Every request that is not over, by its number.
    requests: HashMap<u32, Request>,
    /// Those that docd was not asked yet, the first first.
    to_ask: VecDeque<u32>,
    /// How many docd was asked that are not over.
    open: usize,
    /// The jobs in the list docd tells, if somebody follows it, that no
    /// administrator is asked for and that are not over, and how many names
    /// each waits for an answer about.
    under_way: HashMap<u64, u64>,
    link: Option<Link>,
    /// How many times in a row docd was not reached.
    failures: u32,
    next_try: Option<Instant>,
}

impl Thread {
    pub(super) fn new(socket: PathBuf, queue: Arc<Mutex<Queue>>, bell: Arc<Bell>) -> Thread {
        Thread {
            socket,
            queue,
            bell,
            requests: HashMap::new(),
            to_ask: VecDeque::new(),
            open: 0,
            under_way: HashMap::new(),
            link: None,
            failures: 0,
            next_try: None,
        }
    }

    /// Goes on until nobody can ask any more and docd took all that was
    /// asked.
    pub(super) fn run(mut self) {
        loop {
            let over = self.look_in_queue();
            if self.link.is_none() && !self.requests.is_empty() && self.is_time() {
                self.connect();
            }
            self.make_ready();
            let is_busy = self.link.as_ref().is_some_and(|link| link.taken < link.out.len());
            if over && !is_busy && self.to_ask.is_empty() {
                return;
            }
            self.wait(is_busy);
        }
    }

    /// Takes what was asked, and says whether that was the last of it.
    fn look_in_queue(&mut self) -> bool {
        let (new, dropped, over) = {
            let mut queue = locked(&self.queue);
            (std::mem::take(&mut queue.new), std::mem::take(&mut queue.dropped), queue.over)
        };
        for (id, request) in new {
            if !request.sink.is_followed() {
                // A person waits for this one.
                self.next_try = None;
            }
            self.requests.insert(id, request);
            self.to_ask.push_back(id);
        }
        for id in dropped {
            self.close(id);
        }
        over
    }

    /// Ends a request that nobody waits for.
    fn close(&mut self, id: u32) {
        if self.requests.remove(&id).is_none() {
            return;
        }
        let before = self.to_ask.len();
        self.to_ask.retain(|&waiting| waiting != id);
        if self.to_ask.len() == before {
            self.open -= 1;
            if let Some(link) = &mut self.link {
                link.say(&Asked { id, ask: Ask::Close });
            }
        }
    }

    fn is_time(&self) -> bool {
        self.next_try.is_none_or(|at| at <= Instant::now())
    }

    fn connect(&mut self) {
        match sysapi::net::connect_now(&self.socket) {
            Ok(stream) => {
                let mut link = Link {
                    stream,
                    out: Vec::new(),
                    taken: 0,
                    said: Vec::new(),
                    heard: 0,
                    greeted: None,
                };
                link.say(&Hello { version: VERSION });
                self.link = Some(link);
            }
            Err(_) => self.not_reached(),
        }
    }

    /// Waits longer before the next try, and after a few tells those who
    /// asked that there is no docd.
    fn not_reached(&mut self) {
        let wait = FIRST_WAIT.saturating_mul(1 << self.failures.min(16)).min(LONGEST_WAIT);
        self.failures = self.failures.saturating_add(1);
        self.next_try = Some(Instant::now() + wait);
        if self.failures < TRIES {
            return;
        }
        for (_, request) in self.requests.extract_if(|_, request| !request.sink.is_followed()) {
            request.sink.refuse(Failure::NoService);
        }
        self.to_ask.retain(|id| self.requests.contains_key(id));
    }

    /// Writes further requests down for docd, as long as it takes them.
    fn make_ready(&mut self) {
        let Some(link) = &mut self.link else { return };
        while link.out.len() - link.taken < AHEAD {
            let Some(&id) = self.to_ask.front() else { return };
            let Some(request) = self.requests.get_mut(&id) else {
                self.to_ask.pop_front();
                continue;
            };
            if let Some(ask) = request.ask.take() {
                if self.open == OPEN_MAX {
                    request.ask = Some(ask);
                    return;
                }
                self.open += 1;
                link.say(&Asked { id, ask: ask.clone() });
                if request.sink.is_followed() {
                    request.ask = Some(ask);
                }
            } else if let Some(items) = request.items.pop_front() {
                link.say(&Asked { id, ask: Ask::Items(items) });
            }
            if request.items.is_empty() {
                self.to_ask.pop_front();
            }
        }
    }
}

impl Thread {
    /// Sleeps until docd says something, takes more, something is asked, or
    /// it is time to connect again.
    fn wait(&mut self, is_busy: bool) {
        let events = if is_busy { libc::POLLIN | libc::POLLOUT } else { libc::POLLIN };
        let stream = self.link.as_ref().map(|link| link.stream.as_fd());
        let timeout = match self.next_try {
            Some(at) if stream.is_none() && !self.requests.is_empty() => {
                Some(at.saturating_duration_since(Instant::now()))
            }
            _ => None,
        };
        let mut fds = [PollFd::new(self.bell.fd(), libc::POLLIN), PollFd::optional(stream, events)];
        if poll(&mut fds, timeout).is_err() {
            // A signal: what was waited for is looked at again.
            return;
        }
        let (is_rung, ready) = (fds[0].revents() != 0, fds[1].revents());
        if is_rung {
            self.bell.heard();
        }
        if ready != 0 && self.talk().is_err() {
            self.lost();
        }
    }

    /// Takes what docd said, and writes what it takes. The last answers of
    /// a docd that ended are heard before it is noticed that it did.
    ///
    /// # Errors
    ///
    /// When the connection ended, or what came is not docd's.
    fn talk(&mut self) -> io::Result<()> {
        let Some(link) = &mut self.link else { return Ok(()) };
        let is_open = link.read();
        while let Some(line) = link.next_line()? {
            let line = &link.said[line];
            if link.greeted.is_some() {
                let Answered { id, answer } = serde_json::from_slice(line)?;
                let is_news = hear(&mut self.under_way, &answer);
                let Some(mut request) = self.requests.remove(&id) else { continue };
                match request.sink.take(answer) {
                    Some(sink) => {
                        request.sink = sink;
                        self.requests.insert(id, request);
                    }
                    None => self.open -= 1,
                }
                if is_news {
                    let sinks = self.requests.values_mut().map(|request| &mut request.sink);
                    sinks.for_each(|sink| sink.tell_going(&self.under_way));
                }
            } else {
                let hello: Hello = serde_json::from_slice(line)?;
                if hello.version != VERSION {
                    return Err(io::ErrorKind::Unsupported.into());
                }
                link.greeted = Some(Instant::now());
            }
        }
        if !is_open {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        link.write();
        Ok(())
    }

    /// The connection is over: each who asked on it is told, and what is
    /// followed is asked for again.
    fn lost(&mut self) {
        let since = self.link.take().and_then(|link| link.greeted);
        self.open = 0;
        self.under_way.clear();
        // What was asked for once has nothing left to ask, though some of
        // its items may still wait.
        let is_lost = |request: &Request| !request.sink.is_followed() && request.ask.is_none();
        for (_, request) in self.requests.extract_if(|_, request| is_lost(request)) {
            request.sink.lose();
        }
        self.to_ask.retain(|id| self.requests.contains_key(id));
        for (&id, request) in &mut self.requests {
            if let Sink::Jobs(rows, to) = &mut request.sink {
                // The next docd begins its list anew.
                rows.clear();
                // One who no longer listens has nothing to be told.
                let _ = to.send(JobsNews::Away);
            }
            if request.sink.is_followed() && !self.to_ask.contains(&id) {
                self.to_ask.push_back(id);
            }
        }
        if since.is_some_and(|since| since.elapsed() >= SOUND_AFTER) {
            (self.failures, self.next_try) = (0, None);
        } else {
            self.not_reached();
        }
    }
}

/// Takes what `answer` says of the jobs `under_way`. Returns whether it says
/// something that one who asked for work may wait for.
fn hear(under_way: &mut HashMap<u64, u64>, answer: &Answer) -> bool {
    let mut take = |Row { doing, state, .. }: &Row| match state {
        State::Asking | State::Ended(_) | State::CutOff => {
            under_way.remove(&doing.id);
        }
        State::Clashes(names) => {
            under_way.insert(doing.id, *names);
        }
        _ => {
            under_way.insert(doing.id, 0);
        }
    };
    match answer {
        Answer::Jobs(group) => group.rows.iter().for_each(take),
        Answer::Row(row) => take(row),
        Answer::NoRow(job) => {
            under_way.remove(job);
        }
        Answer::Job(_) => {}
        _ => return false,
    }
    true
}

impl Link {
    /// Writes `said` down for docd.
    fn say(&mut self, said: &impl serde::Serialize) {
        if self.taken == self.out.len() {
            self.out.clear();
            self.taken = 0;
        }
        // A line over the limit cannot come up: items go in groups that fit,
        // and nothing else has a length.
        let _ = lines::write(&mut self.out, said);
    }

    /// Hands docd as much as it takes now. One that ended takes nothing more,
    /// which is noticed only as its last answers are read: they may have come
    /// since they were looked for.
    fn write(&mut self) {
        while self.taken < self.out.len() {
            match self.stream.write(&self.out[self.taken..]) {
                Ok(count @ 1..) => self.taken += count,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Ok(0) | Err(_) => self.taken = self.out.len(),
            }
        }
    }

    /// Reads what is there, and says whether more can come.
    fn read(&mut self) -> bool {
        self.said.drain(..self.heard);
        self.heard = 0;
        let mut part = [0; 16 << 10];
        // The rest of a line stays in the socket until this much was heard.
        while self.said.len() <= LINE_MAX {
            match self.stream.read(&mut part) {
                Ok(0) => return false,
                Ok(count) => self.said.extend_from_slice(&part[..count]),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return false,
            }
        }
        true
    }

    /// Where the next whole line is in what was said.
    fn next_line(&mut self) -> io::Result<Option<Range<usize>>> {
        let rest = &self.said[self.heard..];
        let Some(end) = rest.iter().position(|&byte| byte == b'\n') else {
            if rest.len() > LINE_MAX {
                return Err(io::ErrorKind::InvalidData.into());
            }
            return Ok(None);
        };
        let start = self.heard;
        self.heard += end + 1;
        Ok(Some(start..start + end))
    }
}
