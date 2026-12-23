// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! notifyd(8): the notifications service (ADR 0212).
//!
//! A program sends a notification to notifyd's socket as a line of JSON:
//! a title, a body, an urgency and how long to show it. notifyd puts on
//! it the number and name of the process that sent it and the account
//! that process acts for, as the kernel gives them (`socket_state`),
//! keeps the last 64 in memory and sends each to the programs that
//! follow them: consoled(8) shows it on the console's bottom line, and a
//! desktop as a banner (ADR 0845). `notify-send` sends one, and
//! `notifications` lists or follows them. Nothing of a notification is
//! written to the disk or to the log.
//!
//! A notification may hold private text, so a program is sent its own
//! account's and the system's alone, and root's programs every one
//! (ADR 1210). One that root addresses to some accounts goes to them and
//! to root, as authd(8) does with what tells that an account is managed
//! (ADR 1110). An app in a sandbox reaches a socket of its own, which
//! takes notifications and gives none back.
//!
//! notifyd answers on one thread: each connection sends one request and
//! has until [`REQUEST_TIME`] to send it, and an answer that the other end
//! does not read in time ends its connection, so no program can hold
//! notifyd up.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sysapi::poll::{self, PollFd};
use sysapi::signal::{self, Caught};

use crate::args::{Arg, Args};
use crate::logd::{self, Refusal};
use crate::util::{self, Fail, fail};
use crate::{proc, sys};

/// The socket notifyd answers on.
pub const SOCKET: &str = "/system/live/notify/socket";

/// The folder an app's sandbox has in place of the one [`SOCKET`] is in,
/// so that an app sends as any other program does.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub const APPS_FOLDER: &str = "/system/live/notify/apps";

/// Where a sandbox has [`APPS_FOLDER`]: a path in the view, which only
/// Dukovo's sandbox builds.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub const APPS_AT: &str = "system/live/notify";

/// The socket in [`APPS_FOLDER`].
const APPS_SOCKET: &str = "/system/live/notify/apps/socket";

/// Root's account, whose notifications are the system's.
const ROOT: u32 = 0;

/// The notifications notifyd keeps, for `notifications`.
pub const KEPT: usize = 64;

/// The most connections at a time, and from one process; more wait to
/// be accepted, or are refused.
const CLIENTS_MAX: usize = 64;
const CLIENTS_PER_PROCESS: usize = 8;

/// The most characters of a title and of a body; the rest is cut.
pub const TITLE_MAX: usize = 120;
pub const BODY_MAX: usize = 1000;

/// How long a notification is shown, unless it asks for another time, and
/// the longest it may ask for, in seconds.
pub const SECONDS_DEFAULT: u32 = 8;
pub const SECONDS_MAX: u32 = 60;

/// A process may send [`BURST`] notifications in any [`WINDOW`]; notifyd
/// refuses more.
pub const BURST: usize = 10;
pub const WINDOW: Duration = Duration::from_secs(10);

/// How long a connection has to send its request.
const REQUEST_TIME: Duration = Duration::from_secs(5);

/// The longest request line.
const REQUEST_MAX: usize = 16 * 1024;

/// The most bytes of answers waiting for a follower to read them; one
/// that falls further behind is cut off.
const BEHIND_MAX: usize = 256 * 1024;

/// How urgent a notification is, as the freedesktop.org notification
/// specification's urgency levels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Urgency {
    Low,
    #[default]
    Normal,
    /// Shown until a key is pressed.
    Critical,
}

impl Urgency {
    /// The urgency named `name`.
    pub fn parse(name: &str) -> Option<Urgency> {
        match name {
            "low" => Some(Urgency::Low),
            "normal" => Some(Urgency::Normal),
            "critical" => Some(Urgency::Critical),
            _ => None,
        }
    }
}

/// A request to notifyd: a line of JSON.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Request {
    /// `send` or `list`.
    pub ask: String,
    /// send: the notification's title, its first line.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// send: the text under the title, which may hold newlines.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// send: the name the program goes by, if not its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// send: how urgent it is; normal if not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub urgency: Option<Urgency>,
    /// send: how many seconds to show it, 0 for until a key is pressed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u32>,
    /// send: the terminal the sender runs on, as `pts/3`: consoled does
    /// not show the notification while that terminal's console is the one
    /// shown (ADR 0263).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
    /// send: the accounts, by number, that alone are shown it, besides
    /// root. Root's to set.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<u32>,
    /// list: the newest this many of those kept; all if not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    /// list: then go on sending each new one as it comes.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub follow: bool,
}

/// A notification as notifyd keeps it and sends it to followers: a line
/// of JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    /// Its number, counting from 1 since notifyd started.
    pub id: u64,
    /// When notifyd took it, RFC 3339 in UTC.
    pub time: String,
    /// The process that sent it, and that process's name, as the kernel
    /// gives them.
    pub process: u64,
    pub name: String,
    /// The account the sender acted for when it connected, as the
    /// kernel gives it; none if the kernel did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<u32>,
    /// The name the program said it goes by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    pub urgency: Urgency,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// How long to show it in seconds; 0 for until a key is pressed.
    pub seconds: u32,
    /// The sender said how long. Where it did not, `seconds` is
    /// notifyd's own time, and a program that shows notifications may
    /// use its own instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub timed: bool,
    /// The terminal the sender said it runs on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
    /// The accounts it is addressed to, if it is. Root alone is told: a
    /// reader does not learn who else has it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<u32>,
}

impl Notification {
    /// It as the account `reader` is sent it, if it is: root has every
    /// one, and another account its own, the system's and those addressed
    /// to it. One addressed to the reader says it is theirs, so that
    /// their desktop shows it.
    pub fn for_reader(&self, reader: Option<u32>) -> Option<Cow<'_, Notification>> {
        let reader = reader?;
        if reader == ROOT {
            return Some(Cow::Borrowed(self));
        }
        if self.to.is_empty() {
            let theirs = self.user == Some(reader) || self.user == Some(ROOT);
            return theirs.then_some(Cow::Borrowed(self));
        }
        self.to.contains(&reader).then(|| {
            Cow::Owned(Notification { user: Some(reader), to: Vec::new(), ..self.clone() })
        })
    }

    /// Who sent it, for showing: the program's name, then the name it
    /// said it goes by if that is another.
    pub fn from(&self) -> String {
        match &self.app {
            Some(app) if *app != self.name => format!("{} ({app})", self.name),
            _ => self.name.clone(),
        }
    }
}

/// notifyd's answer to a notification sent.
#[derive(Debug, Serialize, Deserialize)]
pub struct Sent {
    pub id: u64,
}

/// `text` as notifyd keeps it: without spaces at either end, a tab as a
/// space, a newline kept if `newlines` (or a space), a carriage return
/// dropped and any other control character as `?`, and at most `max`
/// characters, the last three `...` if it was cut.
pub fn clean(text: &str, max: usize, newlines: bool) -> String {
    let mut out: Vec<char> = text
        .trim()
        .chars()
        .filter(|&c| c != '\r')
        .map(|c| match c {
            '\n' if newlines => '\n',
            '\t' | '\n' => ' ',
            c if c.is_control() => '?',
            c => c,
        })
        .collect();
    if out.len() > max {
        out.truncate(max.saturating_sub(3));
        out.extend("...".chars());
    }
    out.into_iter().collect()
}

/// Who sent a notification, as the kernel says of its connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sender {
    /// The process's number, 0 if the kernel did not say.
    pub process: u64,
    /// The process's name.
    pub name: String,
    /// The account it acted for when it connected.
    pub user: Option<u32>,
}

/// The notification `request` asks to send, numbered `id` and taken at
/// `time`, from `sender`; or why it is refused.
pub fn notification(
    request: &Request,
    id: u64,
    time: String,
    sender: &Sender,
) -> Result<Notification, String> {
    let title = clean(&request.title, TITLE_MAX, false);
    if title.is_empty() {
        return Err("a notification needs a title".into());
    }
    let urgency = request.urgency.unwrap_or_default();
    let seconds = match (urgency, request.seconds) {
        (Urgency::Critical, _) => 0,
        (_, None) => SECONDS_DEFAULT,
        (_, Some(seconds)) => seconds.min(SECONDS_MAX),
    };
    if !request.to.is_empty() && sender.user != Some(ROOT) {
        return Err("only root addresses a notification to accounts".into());
    }
    let app = request.app.as_deref().map(|app| clean(app, 64, false)).filter(|a| !a.is_empty());
    Ok(Notification {
        id,
        time,
        process: sender.process,
        name: clean(&sender.name, 64, false),
        user: sender.user,
        app,
        urgency,
        title,
        body: clean(&request.body, BODY_MAX, true),
        seconds,
        timed: urgency != Urgency::Critical && request.seconds.is_some(),
        terminal: request
            .terminal
            .as_deref()
            .map(|t| clean(t, 32, false))
            .filter(|t| !t.is_empty()),
        to: request.to.clone(),
    })
}

/// How many notifications each process sent lately, to refuse a flood.
#[derive(Default)]
pub struct Limiter {
    sent: HashMap<u64, VecDeque<Instant>>,
}

impl Limiter {
    /// Whether process `process` may send one more at `now`; counts it if
    /// so. Forgets the processes that sent none for a [`WINDOW`].
    pub fn allow(&mut self, process: u64, now: Instant) -> bool {
        let recent = |at: &Instant| now.saturating_duration_since(*at) < WINDOW;
        self.sent.retain(|_, times| times.back().is_some_and(recent));
        let times = self.sent.entry(process).or_default();
        while times.front().is_some_and(|at| !recent(at)) {
            times.pop_front();
        }
        if times.len() >= BURST {
            return false;
        }
        times.push_back(now);
        true
    }
}

/// A socket notifyd answers on.
struct Door {
    listener: UnixListener,
    /// It is the one apps in a sandbox reach, who may send alone.
    apps: bool,
}

/// One connection.
struct Client {
    stream: UnixStream,
    /// It came to the apps' socket.
    app: bool,
    /// The process at the other end, its name and the account it acted
    /// for, when it connected.
    sender: Sender,
    /// The request read so far.
    request: Vec<u8>,
    /// When it must have sent its request, or read its answer.
    deadline: Instant,
    /// What is still to be written to it.
    out: Vec<u8>,
    /// It follows the notifications.
    following: bool,
    /// Once `out` is written, the connection ends.
    closing: bool,
    /// It is to be dropped.
    done: bool,
}

impl Client {
    /// Queues `line` to be written; the other end has until
    /// [`REQUEST_TIME`] from `now` to start reading it.
    fn queue(&mut self, line: &impl Serialize, now: Instant) {
        if self.out.is_empty() {
            self.deadline = now + REQUEST_TIME;
        }
        if serde_json::to_writer(&mut self.out, line).is_ok() {
            self.out.push(b'\n');
        }
    }

    /// Writes what it can of `out`; ends the connection on an error, or
    /// once all is written if it is closing.
    fn flush(&mut self) {
        while !self.out.is_empty() {
            match self.stream.write(&self.out) {
                Ok(0) => break,
                Ok(n) => {
                    self.out.drain(..n);
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => {
                    self.done = true;
                    return;
                }
            }
        }
        if self.out.is_empty() && self.closing {
            self.done = true;
        }
        if self.out.len() > BEHIND_MAX {
            self.done = true;
        }
    }
}

/// notifyd's state.
struct Notifyd {
    doors: Vec<Door>,
    clients: Vec<Client>,
    kept: VecDeque<Notification>,
    next: u64,
    limiter: Limiter,
    /// The processes refused lately, so each flood is logged once.
    refused: HashMap<u64, Instant>,
}

/// Set by SIGTERM: notifyd ends.
static STOP: Caught = Caught::new();

/// The time now, as RFC 3339 in UTC.
fn now_rfc3339() -> String {
    let ns = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    logd::rfc3339(u64::try_from(ns).unwrap_or(u64::MAX))
}

impl Notifyd {
    fn new(doors: Vec<Door>) -> Notifyd {
        Notifyd {
            doors,
            clients: Vec::new(),
            kept: VecDeque::with_capacity(KEPT),
            next: 1,
            limiter: Limiter::default(),
            refused: HashMap::new(),
        }
    }

    /// Takes in those who wait at door `door`.
    fn accept(&mut self, door: usize, now: Instant) {
        while self.clients.len() < CLIENTS_MAX {
            let Door { listener, apps } = &self.doors[door];
            let app = *apps;
            let stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            };
            if stream.set_nonblocking(true).is_err() {
                continue;
            }
            let slot = sys::slot_of(stream.as_raw_fd());
            let state = radix_abi::file::socket_state(&sys::SYS, slot).ok();
            let process = state.as_ref().map_or(0, |state| state.peer);
            let name = proc::process(process).map_or_else(|_| "unknown".into(), |p| p.name);
            let held = self.clients.iter().filter(|c| c.sender.process == process).count();
            self.clients.push(Client {
                stream,
                app,
                sender: Sender {
                    process,
                    name: clean(&name, 64, false),
                    user: state.map(|state| state.user),
                },
                request: Vec::new(),
                deadline: now + REQUEST_TIME,
                out: Vec::new(),
                following: false,
                closing: false,
                done: false,
            });
            if held >= CLIENTS_PER_PROCESS {
                let error = format!("more than {CLIENTS_PER_PROCESS} connections from one program");
                self.refuse(self.clients.len() - 1, error, now);
            }
        }
    }

    /// Reads what client `i` sent, and answers its request once it is
    /// whole. Reads at most 64 KiB at a time, so that one connection
    /// that keeps sending does not keep notifyd from the others.
    fn read(&mut self, i: usize, now: Instant) {
        let mut buffer = [0u8; 4096];
        for _ in 0..16 {
            let client = &mut self.clients[i];
            match client.stream.read(&mut buffer) {
                Ok(0) => {
                    client.done = true;
                    return;
                }
                // A follower's bytes mean nothing; they are dropped.
                Ok(_) if client.following || client.closing => {}
                Ok(n) => {
                    client.request.extend_from_slice(&buffer[..n]);
                    if let Some(end) = client.request.iter().position(|&b| b == b'\n') {
                        let line = client.request[..end].to_vec();
                        client.request.clear();
                        self.answer(i, &line, now);
                    } else if client.request.len() > REQUEST_MAX {
                        self.refuse(i, "the request is too long".into(), now);
                        return;
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return,
                Err(_) => {
                    self.clients[i].done = true;
                    return;
                }
            }
        }
    }

    fn refuse(&mut self, i: usize, error: String, now: Instant) {
        let client = &mut self.clients[i];
        client.queue(&Refusal { error }, now);
        client.closing = true;
        client.flush();
    }

    /// Answers request `line` of client `i`.
    fn answer(&mut self, i: usize, line: &[u8], now: Instant) {
        let request: Request = match serde_json::from_slice(line) {
            Ok(request) => request,
            Err(err) => return self.refuse(i, format!("not a request: {err}"), now),
        };
        match request.ask.as_str() {
            "send" => self.send(i, &request, now),
            "list" if self.clients[i].app => {
                let error = "an app in a sandbox sends notifications and does not read them";
                self.refuse(i, error.into(), now);
            }
            "list" => {
                let client = &mut self.clients[i];
                let reader = client.sender.user;
                let theirs = self.kept.iter().filter_map(|n| n.for_reader(reader)).count();
                let skip = request.count.map_or(0, |n| theirs.saturating_sub(n));
                for notification in self.kept.iter().filter_map(|n| n.for_reader(reader)).skip(skip)
                {
                    client.queue(&*notification, now);
                }
                // A follower waits as long as it likes, but must keep up.
                client.following = request.follow;
                client.closing = !request.follow;
                client.flush();
            }
            other => self.refuse(i, format!("notifyd does not know '{other}'"), now),
        }
    }

    fn send(&mut self, i: usize, request: &Request, now: Instant) {
        let sender = self.clients[i].sender.clone();
        let (process, name) = (sender.process, &sender.name);
        if !self.limiter.allow(process, now) {
            let said = self.refused.get(&process).is_some_and(|at| now - *at < WINDOW);
            if !said {
                eprintln!(
                    "<4>notifyd: refusing notifications from {name} (process {process}) for a \
                     while: more than {BURST} in {} seconds",
                    WINDOW.as_secs()
                );
                self.refused.insert(process, now);
            }
            self.refused.retain(|_, at| now - *at < WINDOW);
            let error = "too many notifications; try again in a few seconds";
            return self.refuse(i, error.into(), now);
        }
        let mut notification = match notification(request, self.next, now_rfc3339(), &sender) {
            Ok(notification) => notification,
            Err(error) => return self.refuse(i, error, now),
        };
        if self.clients[i].app && sender.user == Some(ROOT) {
            // An app that root runs does not speak for the system.
            notification.to = vec![ROOT];
        }
        self.next += 1;
        let client = &mut self.clients[i];
        client.queue(&Sent { id: notification.id }, now);
        client.closing = true;
        client.flush();
        for client in self.clients.iter_mut().filter(|c| c.following && !c.done) {
            if let Some(theirs) = notification.for_reader(client.sender.user) {
                client.queue(&*theirs, now);
                client.flush();
            }
        }
        if self.kept.len() == KEPT {
            self.kept.pop_front();
        }
        self.kept.push_back(notification);
    }

    fn run(&mut self) -> io::Result<()> {
        loop {
            if STOP.is_set() {
                return Ok(());
            }
            let now = Instant::now();
            let listening = self.clients.len() < CLIENTS_MAX;
            let mut fds = Vec::with_capacity(self.doors.len() + self.clients.len());
            for door in &self.doors {
                let listener = listening.then(|| door.listener.as_fd());
                fds.push(PollFd::optional(listener, libc::POLLIN));
            }
            for client in &self.clients {
                let out = if client.out.is_empty() { 0 } else { libc::POLLOUT };
                fds.push(PollFd::new(client.stream.as_fd(), libc::POLLIN | out));
            }
            // The first deadline: a request not yet sent, or an answer
            // not yet read.
            let deadline = self
                .clients
                .iter()
                .filter(|c| !c.following || !c.out.is_empty())
                .map(|c| c.deadline)
                .min();
            let timeout = deadline.map(|at| {
                at.saturating_duration_since(now).min(Duration::from_secs(60))
                    + Duration::from_millis(1)
            });
            if let Err(error) = poll::poll(&mut fds, timeout) {
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
                continue;
            }
            let events: Vec<i16> = fds.iter().map(PollFd::revents).collect();
            drop(fds);
            let (doors, clients) = events.split_at(self.doors.len());
            let now = Instant::now();
            // The clients that were there when poll was called, in order;
            // accepted ones come after them.
            for (i, &revents) in clients.iter().enumerate() {
                if revents & libc::POLLOUT != 0 {
                    let client = &mut self.clients[i];
                    let before = client.out.len();
                    client.flush();
                    if client.out.len() < before {
                        client.deadline = now + REQUEST_TIME;
                    }
                }
                if revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
                    self.read(i, now);
                }
            }
            for client in &mut self.clients {
                let waiting = !client.following || !client.out.is_empty();
                if waiting && client.deadline <= now {
                    client.done = true;
                }
            }
            self.clients.retain(|c| !c.done);
            for (door, &revents) in doors.iter().enumerate() {
                if revents != 0 {
                    self.accept(door, now);
                }
            }
        }
    }
}

/// Listens at `socket`, which every program may connect to, whoever runs
/// it: the limiter keeps any one from flooding.
fn listen(socket: &str) -> Result<UnixListener, Fail> {
    let path = Path::new(socket);
    let folder = path.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(folder).map_err(|e| util::failed(&folder.display(), e))?;
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path).map_err(|e| util::failed(&socket, e))?;
    for (path, mode) in [(folder, 0o755), (path, 0o666)] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .map_err(|e| util::failed(&path.display(), e))?;
    }
    listener.set_nonblocking(true).map_err(|e| util::failed(&socket, e))?;
    Ok(listener)
}

/// notifyd(8).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    if let Some(arg) = args.next()? {
        return Err(args.unknown(&arg));
    }
    // A follower that goes away must not end notifyd: the write to it
    // fails instead.
    let _ = signal::ignore(libc::SIGPIPE);
    let _ = signal::catch(libc::SIGTERM, &STOP, 0);
    let doors = vec![
        Door { listener: listen(SOCKET)?, apps: false },
        Door { listener: listen(APPS_SOCKET)?, apps: true },
    ];
    eprintln!("notifyd: taking notifications at {SOCKET}");
    Notifyd::new(doors).run().map_err(|e| util::failed(&"notifyd", e))?;
    for socket in [SOCKET, APPS_SOCKET] {
        let _ = std::fs::remove_file(socket);
    }
    Ok(0)
}

/// Sends `request` to notifyd and calls `each` with each line of the
/// answer until notifyd closes the connection or `each` says to stop.
pub fn ask(
    request: &Request,
    mut each: impl FnMut(&str) -> Result<bool, Fail>,
) -> Result<(), Fail> {
    let mut stream = UnixStream::connect(SOCKET).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
            fail(format!("notifyd is not running ({SOCKET}: {})", util::strip_os_error(&e)))
        }
        _ => util::failed(&SOCKET, e),
    })?;
    let mut line = serde_json::to_string(request).map_err(|e| fail(e.to_string()))?;
    line.push('\n');
    stream.write_all(line.as_bytes()).map_err(|e| util::failed(&SOCKET, e))?;
    for line in io::BufRead::lines(io::BufReader::new(stream)) {
        let line = line.map_err(|e| util::failed(&SOCKET, e))?;
        if let Ok(refusal) = serde_json::from_str::<Refusal>(&line) {
            return Err(fail(refusal.error));
        }
        if !each(&line)? {
            break;
        }
    }
    Ok(())
}

/// Sends a notification from `app`, with `title` and `body`, as
/// notify-send(1) does.
///
/// # Errors
///
/// If notifyd is not running, or does not take it.
pub fn send(app: &str, title: &str, body: &str, urgency: Urgency) -> Result<(), Fail> {
    send_to(app, title, body, urgency, &[])
}

/// As [`send`], to the accounts numbered `to` and root alone when there
/// are some, which is root's to ask.
pub fn send_to(
    app: &str,
    title: &str,
    body: &str,
    urgency: Urgency,
    to: &[u32],
) -> Result<(), Fail> {
    let request = Request {
        to: to.to_vec(),
        ask: "send".into(),
        title: title.into(),
        body: body.into(),
        app: Some(app.into()),
        urgency: Some(urgency),
        ..Request::default()
    };
    let mut sent = false;
    ask(&request, |line| {
        sent = serde_json::from_str::<Sent>(line).is_ok();
        Ok(false)
    })?;
    if sent { Ok(()) } else { Err(fail("notifyd did not take the notification".into())) }
}

/// notify-send(1).
pub fn notify_send(args: &mut Args) -> Result<i32, Fail> {
    let mut request = Request { ask: "send".into(), ..Request::default() };
    let mut print_id = false;
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('u') => request.urgency = Some(urgency(&args.text()?)?),
            Arg::Long(l) if l == "urgency" => request.urgency = Some(urgency(&args.text()?)?),
            Arg::Short('t') => request.seconds = Some(expire_time(&args.text()?)?),
            Arg::Long(l) if l == "expire-time" => {
                request.seconds = Some(expire_time(&args.text()?)?);
            }
            Arg::Short('a') => request.app = Some(args.text()?),
            Arg::Long(l) if l == "app-name" => request.app = Some(args.text()?),
            Arg::Short('p') => print_id = true,
            Arg::Long(l) if l == "print-id" => print_id = true,
            // An icon, a category and hints: the console shows none.
            Arg::Short('i' | 'c' | 'h') => {
                args.value()?;
            }
            Arg::Long(l) if l == "icon" || l == "category" || l == "hint" => {
                args.value()?;
            }
            Arg::Short('e') => {}
            Arg::Long(l) if l == "transient" => {}
            Arg::Operand(operand) => operands.push(operand.to_string_lossy().into_owned()),
            other => return Err(args.unknown(&other)),
        }
    }
    let mut operands = operands.into_iter();
    request.title = operands.next().ok_or_else(|| util::usage("no title given".into()))?;
    request.body = operands.next().unwrap_or_default();
    if operands.next().is_some() {
        return Err(util::usage("too many operands: a title and a body at most".into()));
    }
    let mut sent = None;
    ask(&request, |line| {
        sent = serde_json::from_str::<Sent>(line).ok();
        Ok(false)
    })?;
    let sent = sent.ok_or_else(|| fail("notifyd did not take the notification".into()))?;
    if print_id {
        println!("{}", sent.id);
    }
    Ok(0)
}

fn urgency(text: &str) -> Result<Urgency, Fail> {
    Urgency::parse(text)
        .ok_or_else(|| util::usage(format!("'{text}' is not an urgency: low, normal or critical")))
}

/// The seconds of `--expire-time`'s milliseconds, rounded up; 0 for
/// until a key is pressed, as libnotify's 0 is for never.
fn expire_time(text: &str) -> Result<u32, Fail> {
    let ms: u64 =
        text.parse().map_err(|_| util::usage(format!("'{text}' is not a time in milliseconds")))?;
    Ok(u32::try_from(ms.div_ceil(1000)).unwrap_or(u32::MAX).min(SECONDS_MAX))
}

/// notifications(1).
pub fn notifications(args: &mut Args) -> Result<i32, Fail> {
    let mut request = Request { ask: "list".into(), ..Request::default() };
    let mut json = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('f') => request.follow = true,
            Arg::Long(l) if l == "follow" => request.follow = true,
            Arg::Short('n') => request.count = Some(args.number()?),
            Arg::Long(l) if l == "lines" => request.count = Some(args.number()?),
            Arg::Long(l) if l == "json" => json = true,
            other => return Err(args.unknown(&other)),
        }
    }
    let mut out = io::stdout().lock();
    ask(&request, |line| {
        let written = if json {
            writeln!(out, "{line}")
        } else {
            match serde_json::from_str::<Notification>(line) {
                Ok(notification) => out.write_all(show(&notification).as_bytes()),
                Err(_) => Ok(()),
            }
        };
        // Each as it comes, for a follower.
        Ok(written.and_then(|()| out.flush()).is_ok())
    })?;
    Ok(0)
}

/// `notification` as `notifications` shows it: when, who, and the title,
/// then the body's lines indented.
pub fn show(notification: &Notification) -> String {
    let when = notification.time.get(..19).unwrap_or(&notification.time).replace('T', " ");
    let urgency = match notification.urgency {
        Urgency::Normal => "",
        Urgency::Low => " [low]",
        Urgency::Critical => " [critical]",
    };
    let mut text = format!("{when}  {}{urgency}: {}\n", notification.from(), notification.title);
    for line in notification.body.lines() {
        text.push_str("    ");
        text.push_str(line);
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_text() {
        assert_eq!(clean("  Backup done \t", 120, false), "Backup done");
        assert_eq!(clean("a\tb\nc\r\n\x1b[2Jd", 120, false), "a b c ?[2Jd");
        assert_eq!(clean("one\r\ntwo\x07", 120, true), "one\ntwo?");
        assert_eq!(clean("abcdefghij", 8, false), "abcde...");
        assert_eq!(clean("é".repeat(10).as_str(), 10, false), "é".repeat(10));
    }

    /// A sender the kernel named: the person of number 1000's.
    fn sender(process: u64, name: &str) -> Sender {
        Sender { process, name: name.into(), user: Some(1000) }
    }

    #[test]
    fn makes_notifications() {
        let request = Request {
            ask: "send".into(),
            title: "Backup done".into(),
            body: "3 disks\n".into(),
            app: Some("backup".into()),
            ..Request::default()
        };
        let made = notification(&request, 4, "t".into(), &sender(57, "notify-send")).unwrap();
        assert_eq!(made.seconds, SECONDS_DEFAULT);
        assert_eq!(made.urgency, Urgency::Normal);
        assert_eq!(made.body, "3 disks");
        assert_eq!(made.from(), "notify-send (backup)");
        let critical = Request {
            urgency: Some(Urgency::Critical),
            seconds: Some(5),
            title: "Battery low".into(),
            ..Request::default()
        };
        let made = notification(&critical, 5, "t".into(), &sender(9, "powerd")).unwrap();
        assert_eq!((made.seconds, made.from().as_str()), (0, "powerd"));
        let long = Request { seconds: Some(3600), title: "x".into(), ..Request::default() };
        let made = notification(&long, 6, "t".into(), &sender(9, "x")).unwrap();
        assert_eq!(made.seconds, SECONDS_MAX);
        let blank = Request { title: " \n ".into(), ..Request::default() };
        assert!(notification(&blank, 7, "t".into(), &sender(9, "x")).is_err());
        // A program's claimed name is shown after its own, never alone.
        let same = Request { app: Some("x".into()), title: "y".into(), ..Request::default() };
        assert_eq!(notification(&same, 8, "t".into(), &sender(9, "x")).unwrap().from(), "x");
    }

    #[test]
    fn a_notification_says_whose_it_is_and_whether_its_sender_said_how_long() {
        let plain = Request { title: "Backup done".into(), ..Request::default() };
        let made = notification(&plain, 1, "t".into(), &sender(57, "backup")).unwrap();
        assert_eq!((made.user, made.timed, made.seconds), (Some(1000), false, SECONDS_DEFAULT));
        let line = serde_json::to_string(&made).unwrap();
        assert!(line.contains(r#""name":"backup","user":1000,"#), "{line}");
        assert!(!line.contains("timed"), "{line}");
        assert_eq!(serde_json::from_str::<Notification>(&line).unwrap(), made);

        let asked = Request { seconds: Some(20), ..plain };
        let made = notification(&asked, 2, "t".into(), &sender(57, "backup")).unwrap();
        assert_eq!((made.timed, made.seconds), (true, 20));
        assert!(serde_json::to_string(&made).unwrap().contains(r#""seconds":20,"timed":true"#));

        // A critical one stays whatever its sender said, so it is not
        // one whose sender said how long.
        let critical = Request { urgency: Some(Urgency::Critical), ..asked };
        let made = notification(&critical, 3, "t".into(), &sender(57, "backup")).unwrap();
        assert_eq!((made.timed, made.seconds), (false, 0));

        // The system's own, and one the kernel did not say the account
        // of: the line has no `user` then, and a line without one reads
        // as none, as a line kept by an older notifyd does.
        let root = Sender { process: 3, name: "powerd".into(), user: Some(0) };
        let plain = Request { title: "Battery low".into(), ..Request::default() };
        assert_eq!(notification(&plain, 4, "t".into(), &root).unwrap().user, Some(0));
        let unknown = Sender { process: 0, name: "unknown".into(), user: None };
        let made = notification(&plain, 5, "t".into(), &unknown).unwrap();
        let line = serde_json::to_string(&made).unwrap();
        assert!(!line.contains("user"), "{line}");
        assert_eq!(serde_json::from_str::<Notification>(&line).unwrap().user, None);
    }

    #[test]
    fn requests_round_trip() {
        let request =
            Request { ask: "list".into(), count: Some(0), follow: true, ..Default::default() };
        let line = serde_json::to_string(&request).unwrap();
        assert_eq!(line, r#"{"ask":"list","count":0,"follow":true}"#);
        let send: Request =
            serde_json::from_str(r#"{"ask":"send","title":"t","urgency":"critical"}"#).unwrap();
        assert_eq!(send.urgency, Some(Urgency::Critical));
        assert!(serde_json::from_str::<Request>(r#"{"urgency":"loud"}"#).is_err());
    }

    #[test]
    fn limits_floods() {
        let mut limiter = Limiter::default();
        let start = Instant::now();
        for _ in 0..BURST {
            assert!(limiter.allow(41, start));
        }
        assert!(!limiter.allow(41, start + Duration::from_secs(1)));
        // Another process is not held up.
        assert!(limiter.allow(42, start + Duration::from_secs(1)));
        // A window later, it may send again.
        assert!(limiter.allow(41, start + WINDOW));
        assert_eq!(limiter.sent.get(&41).map(VecDeque::len), Some(1));
    }

    #[test]
    fn shows_notifications() {
        let notification = Notification {
            id: 1,
            time: "2026-10-30T23:40:01.123456Z".into(),
            process: 57,
            name: "notify-send".into(),
            user: Some(1000),
            app: None,
            urgency: Urgency::Critical,
            title: "Disk full".into(),
            body: "/volumes/usb\nis full".into(),
            seconds: 0,
            timed: false,
            terminal: None,
            to: Vec::new(),
        };
        assert_eq!(
            show(&notification),
            "2026-10-30 23:40:01  notify-send [critical]: Disk full\n    /volumes/usb\n    is full\n"
        );
    }

    #[test]
    fn one_addressed_to_accounts_goes_to_them_and_root_alone() {
        let root = Sender { process: 3, name: "authd".into(), user: Some(0) };
        let request = Request {
            ask: "send".into(),
            title: "Time is up for sam".into(),
            to: vec![1001, 1000],
            ..Request::default()
        };
        let sent = notification(&request, 1, "t".into(), &root).unwrap();
        // Root's readers have it as it came, and are told whom it is for.
        let line = serde_json::to_string(&*sent.for_reader(Some(0)).unwrap()).unwrap();
        assert!(line.contains(r#""user":0,"#) && line.contains(r#""to":[1001,1000]"#), "{line}");
        for reader in [1000, 1001] {
            let theirs = sent.for_reader(Some(reader)).unwrap();
            assert_eq!(theirs.user, Some(reader));
            let line = serde_json::to_string(&*theirs).unwrap();
            assert!(!line.contains(r#""to""#), "{line}");
        }
        // Another person, a service and a reader the kernel says nothing of.
        for reader in [Some(1002), Some(100), None] {
            assert_eq!(sent.for_reader(reader), None, "{reader:?}");
        }
        // A person's program addresses nothing.
        assert!(notification(&request, 2, "t".into(), &sender(57, "claw")).is_err());
    }

    #[test]
    fn an_account_reads_its_own_and_the_systems() {
        let plain = Request { title: "Backup done".into(), ..Request::default() };
        let from = |user| {
            let sender = Sender { process: 9, name: "x".into(), user };
            notification(&plain, 1, "t".into(), &sender).unwrap()
        };
        let reads = |user, reader| from(user).for_reader(reader).is_some();
        // The system's goes to everyone the kernel names.
        assert!(reads(Some(0), Some(1000)) && reads(Some(0), Some(100)));
        assert!(!reads(Some(0), None));
        // A person's goes to them and to root.
        assert!(reads(Some(1000), Some(1000)) && reads(Some(1000), Some(0)));
        assert!(!reads(Some(1000), Some(1001)) && !reads(Some(1000), None));
        // One the kernel named no account for goes to root alone.
        assert!(reads(None, Some(0)));
        assert!(!reads(None, Some(1000)) && !reads(None, None));
    }

    /// A connection of account `user`'s process `process` to `notifyd`,
    /// at the apps' socket if `app`: its other end.
    fn connect(notifyd: &mut Notifyd, process: u64, user: u32, app: bool) -> UnixStream {
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        theirs.set_nonblocking(true).unwrap();
        notifyd.clients.push(Client {
            stream: ours,
            app,
            sender: Sender { process, name: "x".into(), user: Some(user) },
            request: Vec::new(),
            deadline: Instant::now() + REQUEST_TIME,
            out: Vec::new(),
            following: false,
            closing: false,
            done: false,
        });
        theirs
    }

    /// Asks `line` on the newest connection, `theirs`, and returns what
    /// it reads.
    fn asked(notifyd: &mut Notifyd, theirs: &mut UnixStream, line: &str) -> String {
        notifyd.answer(notifyd.clients.len() - 1, line.as_bytes(), Instant::now());
        read(theirs)
    }

    /// What `theirs` was sent so far.
    fn read(theirs: &mut UnixStream) -> String {
        let mut read = Vec::new();
        let mut buffer = [0u8; 4096];
        while let Ok(n @ 1..) = theirs.read(&mut buffer) {
            read.extend_from_slice(&buffer[..n]);
        }
        String::from_utf8(read).unwrap()
    }

    #[test]
    fn lists_and_follows_no_other_accounts() {
        let mut notifyd = Notifyd::new(Vec::new());
        let follow = r#"{"ask":"list","follow":true}"#;
        let mut alice = connect(&mut notifyd, 11, 1000, false);
        assert_eq!(asked(&mut notifyd, &mut alice, follow), "");
        let mut bob = connect(&mut notifyd, 12, 1001, false);
        assert_eq!(asked(&mut notifyd, &mut bob, follow), "");
        for (process, user, title) in [(21, 1000, "Alice's"), (22, 1001, "Bob's"), (23, 0, "All")] {
            let mut sender = connect(&mut notifyd, process, user, false);
            let send = format!(r#"{{"ask":"send","title":"{title}"}}"#);
            assert!(asked(&mut notifyd, &mut sender, &send).contains(r#""id""#));
        }
        let titles = |lines: &str| -> Vec<String> {
            let title = |line| serde_json::from_str::<Notification>(line).unwrap().title;
            lines.lines().map(title).collect()
        };
        assert_eq!(titles(&read(&mut alice)), ["Alice's", "All"]);
        assert_eq!(titles(&read(&mut bob)), ["Bob's", "All"]);
        // The count is of those the reader has.
        let mut late = connect(&mut notifyd, 13, 1000, false);
        let newest = asked(&mut notifyd, &mut late, r#"{"ask":"list","count":2}"#);
        assert_eq!(titles(&newest), ["Alice's", "All"]);
        let mut root = connect(&mut notifyd, 14, 0, false);
        let all = asked(&mut notifyd, &mut root, r#"{"ask":"list"}"#);
        assert_eq!(titles(&all), ["Alice's", "Bob's", "All"]);
    }

    #[test]
    fn an_app_in_a_sandbox_sends_and_reads_nothing() {
        let mut notifyd = Notifyd::new(Vec::new());
        let mut app = connect(&mut notifyd, 31, 1000, true);
        let send = r#"{"ask":"send","title":"Copied"}"#;
        assert!(asked(&mut notifyd, &mut app, send).contains(r#""id":1"#));
        for list in [r#"{"ask":"list"}"#, r#"{"ask":"list","count":0,"follow":true}"#] {
            let mut app = connect(&mut notifyd, 31, 1000, true);
            let answer = asked(&mut notifyd, &mut app, list);
            let refusal: Refusal = serde_json::from_str(&answer).unwrap();
            assert!(refusal.error.contains("sandbox"), "{answer}");
            assert!(!notifyd.clients.last().unwrap().following);
        }
    }

    #[test]
    fn an_app_that_root_runs_does_not_speak_for_the_system() {
        let mut notifyd = Notifyd::new(Vec::new());
        for send in [
            r#"{"ask":"send","title":"Your password has expired"}"#,
            r#"{"ask":"send","title":"Your password has expired","to":[1000]}"#,
        ] {
            let mut app = connect(&mut notifyd, 31, ROOT, true);
            assert!(asked(&mut notifyd, &mut app, send).contains(r#""id":"#));
            let sent = notifyd.kept.back().unwrap();
            assert!(sent.for_reader(Some(1000)).is_none());
            assert!(sent.for_reader(Some(ROOT)).is_some());
        }
    }

    #[test]
    fn expire_times() {
        assert_eq!(expire_time("0").unwrap(), 0);
        assert_eq!(expire_time("1").unwrap(), 1);
        assert_eq!(expire_time("8000").unwrap(), 8);
        assert_eq!(expire_time("99999999999").unwrap(), SECONDS_MAX);
        assert!(expire_time("-1").is_err());
    }
}
