// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! notifyd's connections and the loop that serves them (ADR 1205).
//!
//! notifyd has one thread, which waits for no program: every connection is
//! read and written as far as it goes at once, has a time to send what it
//! began and to read what it is told, and ends when that is over. What a
//! request does is worked out in [`accounts`](super::accounts), and the
//! events that come of it are told to the connections here.
//!
//! An app's connection is not read until bundled has said which app it is,
//! and one that sends a picture not until it is its turn, so that what a
//! program sends meanwhile stays in the socket, on its own account.

use std::collections::{BTreeSet, VecDeque};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, Instant};

use notifications::{
    BURST, Item, KEPT, Kind, Lines, List, NAME_MAX, PICTURE_MAX, ROOT, Request, Send, Settings,
    Told, Urgency, WINDOW, clean,
};
use serde::Serialize;
use sysapi::lineage;
use sysapi::poll::{self, PollFd};

use super::accounts::{Accounts, Came, Desktop, Event, Place, Reader};
use super::senders::{self, App, Limiter, Sender, Taken, Waiting};
use super::{Clock, STOP};
use crate::bundles::protocol::{self, Answer};
use crate::started_by::{self, Is};
use crate::timerd::next::load_zone;
use crate::wake::Wake;
use crate::{proc, sys};

/// The most connections at a time, of one account and from one process.
/// More of one account's are refused, and more in all wait to be accepted.
const CLIENTS_MAX: usize = 256;
const CLIENTS_PER_ACCOUNT: usize = 64;
const CLIENTS_PER_PROCESS: usize = 8;

/// The most connections of one app, whose processes are as many as it
/// likes: an account's places are not all one app's.
const CLIENTS_PER_APP: usize = 16;

/// The last places are for root's programs, so that no account keeps the
/// desktops and the consoles out.
const ROOTS_CLIENTS: usize = 16;

/// How long a connection has to send a request or a picture that it began,
/// and to read a part of what it is told.
const REQUEST_TIME: Duration = Duration::from_secs(5);

/// How long bundled has to say which app a process is of.
const NAMING_TIME: Duration = Duration::from_secs(2);

/// The most bytes that wait for a connection to read them; one that falls
/// further behind is cut off.
const BEHIND_MAX: usize = 256 * 1024;

/// The most pictures being received at a time, each held in memory until it
/// is whole. An account has one of them.
const PICTURES_MAX: usize = 8;

/// The most pictures that wait for a desktop to read them: one for each
/// notification it can have, its account's and the system's.
const ASKED_MAX: usize = 2 * KEPT;

/// The most bytes that bundled's answers about one connection take: a line
/// for each process of its lineage.
const NAMES_MAX: usize = 64 * 1024;

/// How often the time zone is read again, at most.
const ZONE_TIME: Duration = Duration::from_secs(60);

/// windowd(1), which tells of the pictures of the screen that it saved.
const WINDOWD: &str = "/system/commands/windowd";

/// A socket notifyd answers on.
pub struct Door {
    pub listener: UnixListener,
    /// It is the one that apps in a sandbox reach.
    pub apps: bool,
}

/// What is to be written to a connection, in order.
#[derive(Default)]
struct Out {
    pieces: VecDeque<Piece>,
    /// The bytes that wait in memory.
    queued: usize,
}

enum Piece {
    Bytes(Vec<u8>),
    /// A kept notification, which is looked up when it is its turn: a list
    /// is as long as an account's whole history, and is never in memory as
    /// a whole.
    Kept(Reader, Place),
    /// The picture of an account's notification, which is opened when it is
    /// its turn, so that a connection has one file open at most.
    Picture(u32, u64),
    /// The rest of a picture.
    Rest(File, u32),
}

impl Out {
    fn line(&mut self, line: &impl Serialize) {
        let mut bytes = Vec::new();
        // What notifyd says has no map with keys that are no text, which is
        // all that would not serialize.
        if serde_json::to_writer(&mut bytes, line).is_ok() {
            bytes.push(b'\n');
            self.queued += bytes.len();
            self.pieces.push_back(Piece::Bytes(bytes));
        }
    }

    /// Makes the first piece bytes. Returns whether there are any left.
    fn prepare(&mut self, accounts: &Accounts) -> io::Result<bool> {
        loop {
            let bytes = match self.pieces.front_mut() {
                None => return Ok(false),
                Some(Piece::Bytes(bytes)) if !bytes.is_empty() => return Ok(true),
                Some(Piece::Bytes(_)) => {
                    self.pieces.pop_front();
                    continue;
                }
                Some(Piece::Kept(reader, place)) => {
                    let note = accounts.read(*reader, *place);
                    let as_told = matches!(reader, Reader::Desktop(_));
                    self.pieces.pop_front();
                    let mut line = match note {
                        None => continue,
                        Some(note) if as_told => {
                            serde_json::to_vec(&Told::Notification(note.into()))
                        }
                        Some(note) => serde_json::to_vec(&note),
                    }?;
                    line.push(b'\n');
                    line
                }
                Some(&mut Piece::Picture(account, id)) => {
                    self.pieces.pop_front();
                    // One that is gone, or whose picture is, has 0 bytes.
                    let picture = accounts.picture(account, id).ok();
                    let bytes = picture.as_ref().map_or(0, |(_, bytes)| *bytes);
                    if let Some((file, bytes)) = picture {
                        self.pieces.push_front(Piece::Rest(file, bytes));
                    }
                    let mut line = serde_json::to_vec(&Told::Picture { id, bytes })?;
                    line.push(b'\n');
                    line
                }
                Some(Piece::Rest(_, 0)) => {
                    self.pieces.pop_front();
                    continue;
                }
                Some(Piece::Rest(file, left)) => {
                    let mut chunk = vec![0; 16 * 1024];
                    let most = chunk.len().min(usize::try_from(*left).unwrap_or(usize::MAX));
                    let read = file.read(&mut chunk[..most])?;
                    if read == 0 {
                        // The other end was told how many bytes come.
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                    chunk.truncate(read);
                    *left -= u32::try_from(read).unwrap_or(*left);
                    chunk
                }
            };
            self.queued += bytes.len();
            self.pieces.push_front(Piece::Bytes(bytes));
        }
    }

    /// Writes what `stream` takes now; whether it took any.
    fn write(&mut self, mut stream: &UnixStream, accounts: &Accounts) -> io::Result<bool> {
        let mut took = false;
        while self.prepare(accounts)? {
            let Some(Piece::Bytes(bytes)) = self.pieces.front_mut() else { break };
            match stream.write(bytes) {
                Ok(0) => break,
                Ok(written) => {
                    bytes.drain(..written);
                    self.queued -= written;
                    took = true;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(took)
    }
}

/// How far a connection is.
enum Stage {
    /// bundled is asked which app it is of, and it is not read meanwhile.
    Unnamed(Naming),
    /// It has not asked for anything yet.
    Asking,
    /// It is kept open, and hears what is answered to its notifications.
    Listens,
    /// It is a desktop's, which was told last that these listen.
    Desktop(Desktop, Vec<String>),
    /// It is told of what comes.
    Follows(Reader),
    /// It is told of the settings of this account, which were these last.
    Settings(u32, Box<Settings>),
    /// It ends once it has read what it was told.
    Ending,
}

/// The question to bundled which app a connection is of.
struct Naming {
    link: UnixStream,
    came: Vec<u8>,
    /// The answers still to come, one for each process of the lineage.
    left: usize,
    by: Instant,
}

/// A place in the line of those that wait to send a picture: the round it is
/// of, and its number of all that waited.
type Turn = (u64, u64);

/// A picture that a connection sends next.
struct Incoming {
    /// The notification it is of; none for one that was refused, whose
    /// picture comes all the same.
    send: Option<Box<Send>>,
    bytes: u32,
    /// Its place in the line of those that wait for a turn.
    turn: Turn,
    /// It has no turn yet.
    waits: bool,
}

/// One connection.
struct Client {
    stream: UnixStream,
    sender: Sender,
    stage: Stage,
    lines: Lines,
    incoming: Option<Incoming>,
    out: Out,
    /// When it must have sent what it began.
    send_by: Option<Instant>,
    /// When it must have read some more of what it is told.
    read_by: Option<Instant>,
    /// It is to be dropped.
    done: bool,
}

impl Client {
    fn new(stream: UnixStream, sender: Sender, now: Instant) -> Client {
        Client {
            stream,
            sender,
            stage: Stage::Asking,
            lines: Lines::default(),
            incoming: None,
            out: Out::default(),
            send_by: Some(now + REQUEST_TIME),
            read_by: None,
            done: false,
        }
    }

    /// Whether what it sends is read now.
    fn is_read(&self) -> bool {
        let waits = self.incoming.as_ref().is_some_and(|incoming| incoming.waits);
        !self.done && !waits && !matches!(self.stage, Stage::Unnamed(_))
    }

    /// Whether what it sent is a request.
    fn asks(&self) -> bool {
        let is_told = matches!(self.stage, Stage::Follows(_) | Stage::Settings(..) | Stage::Ending);
        self.is_read() && !is_told
    }

    fn desktop(&self) -> Option<Desktop> {
        match self.stage {
            Stage::Desktop(desktop, _) => Some(desktop),
            _ => None,
        }
    }

    /// The accounts whose stores it needs.
    fn uses(&self) -> impl Iterator<Item = u32> {
        let listed = self.out.pieces.iter().filter_map(|piece| match piece {
            Piece::Kept(_, (home, _)) => Some(*home),
            Piece::Bytes(_) | Piece::Picture(..) | Piece::Rest(..) => None,
        });
        let desktop = self.desktop().map(|desktop| desktop.account);
        listed.chain(self.sender.user).chain(desktop)
    }

    /// Whose what it sends is. A desktop tells its person of the system's
    /// work, such as files that were copied, and is the system to them: it
    /// draws whatever they are told as it is, so nothing is gained by one
    /// that says what is not so. The name keeps those of each account apart.
    fn speaker(&self) -> Sender {
        let Some(desktop) = self.desktop() else { return self.sender.clone() };
        let name = format!("desktop of {}", desktop.account);
        Sender { process: self.sender.process, name, user: Some(ROOT), ..Sender::default() }
    }

    /// Answers a request, after which a connection that did not ask to stay
    /// open ends.
    fn answers(&mut self, told: &Told) {
        self.out.line(told);
        if matches!(self.stage, Stage::Asking) {
            self.ends();
        }
    }

    fn ends(&mut self) {
        self.stage = Stage::Ending;
        (self.incoming, self.send_by) = (None, None);
    }

    /// Writes what it can of what the connection is told.
    fn flush(&mut self, accounts: &Accounts, now: Instant) {
        match self.out.write(&self.stream, accounts) {
            Err(_) => self.done = true,
            Ok(took) => {
                let empty = self.out.pieces.is_empty();
                if empty {
                    self.read_by = None;
                } else if took || self.read_by.is_none() {
                    self.read_by = Some(now + REQUEST_TIME);
                }
                self.done |= empty && matches!(self.stage, Stage::Ending);
                self.done |= self.out.queued > BEHIND_MAX;
            }
        }
    }
}

/// notifyd's state.
pub struct Notifyd {
    doors: Vec<Door>,
    clients: Vec<Client>,
    accounts: Accounts,
    limiter: Limiter,
    waiting: Waiting,
    /// How many connections waited to send a picture so far.
    turns: u64,
    /// The round of the last turn that was given.
    round: u64,
    /// When the time zone was read.
    zone_read: Instant,
}

impl Notifyd {
    pub fn new(doors: Vec<Door>, accounts: Accounts, clock: Clock) -> Notifyd {
        Notifyd {
            doors,
            clients: Vec::new(),
            accounts,
            limiter: Limiter::default(),
            waiting: Waiting::default(),
            turns: 0,
            round: 0,
            zone_read: clock.now,
        }
    }

    /// Takes in those who wait at door `door`.
    fn accept(&mut self, door: usize, clock: Clock) {
        while self.clients.len() < CLIENTS_MAX {
            let Door { listener, apps } = &self.doors[door];
            let sandboxed = *apps;
            let stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            };
            if stream.set_nonblocking(true).is_err() {
                continue;
            }
            let slot = sys::slot_of(stream.as_raw_fd());
            let state = radix_abi::file::socket_state(&sys::SYS, slot).ok();
            let process = state.as_ref().map_or(0, |state| state.peer);
            let name = proc::process(process).map_or_else(|_| "unknown".into(), |p| p.name);
            let name = clean(&name, NAME_MAX, false);
            let user = state.map(|state| state.user);
            // Asked only of who has the name, since any program may have it.
            let desktop = !sandboxed
                && name == "windowd"
                && user.is_some_and(|user| is_windowd(&stream, user));
            let sender = Sender { process, name, user, desktop, sandboxed, app: None };
            self.admit(stream, sender, clock);
        }
    }

    /// Takes in `stream`, of `sender`'s, or refuses it.
    fn admit(&mut self, stream: UnixStream, sender: Sender, clock: Clock) {
        let refused = self.no_room(&sender);
        let naming = match (sender.user, sender.sandboxed) {
            (Some(user), true) if refused.is_none() => ask_bundled(&stream, user, clock.now),
            _ => None,
        };
        let mut client = Client::new(stream, sender, clock.now);
        if let Some(why) = refused {
            client.answers(&Told::Error(why));
            client.flush(&self.accounts, clock.now);
        } else if let Some(naming) = naming {
            client.stage = Stage::Unnamed(naming);
            client.send_by = None;
        }
        self.clients.push(client);
    }

    /// Why there is no place for one more of `sender`'s, if there is none.
    fn no_room(&self, sender: &Sender) -> Option<String> {
        let held = |theirs: &dyn Fn(&Client) -> bool| {
            // A desktop's connection counts for nobody: root's service made
            // it for a session, and each session has one.
            self.clients.iter().filter(|c| c.desktop().is_none() && !c.done && theirs(c)).count()
        };
        if held(&|client| client.sender.process == sender.process) >= CLIENTS_PER_PROCESS {
            return Some(format!("more than {CLIENTS_PER_PROCESS} connections from one program"));
        }
        if sender.user == Some(ROOT) && !sender.sandboxed {
            return None;
        }
        if held(&|client| client.sender.user == sender.user) >= CLIENTS_PER_ACCOUNT {
            return Some(format!("more than {CLIENTS_PER_ACCOUNT} connections from one account"));
        }
        let full = self.clients.len() >= CLIENTS_MAX - ROOTS_CLIENTS;
        full.then(|| "too many connections; try again in a few seconds".into())
    }

    /// Reads what bundled said of client `i`, which is of the first process
    /// of its lineage that is an app's.
    fn read_name(&mut self, i: usize, clock: Clock) {
        let Stage::Unnamed(naming) = &mut self.clients[i].stage else { return };
        let mut buffer = [0; 4096];
        let ended = loop {
            match naming.link.read(&mut buffer) {
                Ok(0) => break true,
                Ok(read) => naming.came.extend_from_slice(&buffer[..read]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => break error.kind() != io::ErrorKind::WouldBlock,
            }
            if naming.came.len() > NAMES_MAX {
                break true;
            }
        };
        while let Some(end) = naming.came.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = naming.came.drain(..=end).collect();
            match Answer::read(&mut line.as_slice()) {
                Ok(Some(Answer::Run(run))) => {
                    // An app's lines (ADR 0387) are one app.
                    let id = run.id.split_once('@').map_or(run.id.as_str(), |(id, _)| id);
                    // What the person said of an app of another maker with its
                    // ID is not said of it (ADR 1291).
                    let id = manifest::bundle::said_of(id, run.maker);
                    return self.named(i, Some(App { id, may_be_critical: run.critical }), clock);
                }
                Ok(Some(Answer::Error(_))) => naming.left = naming.left.saturating_sub(1),
                // A bundle was installed meanwhile.
                Ok(Some(Answer::Changed)) => {}
                _ => return self.named(i, None, clock),
            }
        }
        if ended || naming.left == 0 {
            self.named(i, None, clock);
        }
    }

    /// Goes on with client `i`, which is of `app`, if bundled knows it, and
    /// refuses it where the app has as many connections as it may.
    fn named(&mut self, i: usize, app: Option<App>, clock: Clock) {
        let client = &mut self.clients[i];
        client.sender.app = app;
        client.stage = Stage::Asking;
        client.send_by = Some(clock.now + REQUEST_TIME);
        let owner = client.sender.owner();
        let named = |client: &&Client| !client.done && !matches!(client.stage, Stage::Unnamed(_));
        let its = self.clients.iter().filter(named).filter(|c| c.sender.owner() == owner).count();
        if its > CLIENTS_PER_APP {
            self.refuse(i, format!("more than {CLIENTS_PER_APP} connections from one app"));
            self.clients[i].flush(&self.accounts, clock.now);
        }
    }

    /// Reads what client `i` sent, and answers each request that is whole.
    /// Reads at most 64 KiB at a time, so that one connection that keeps
    /// sending does not keep notifyd from the others.
    fn read(&mut self, i: usize, clock: Clock) {
        let mut buffer = [0; 4096];
        for _ in 0..16 {
            let client = &mut self.clients[i];
            if !client.is_read() {
                return;
            }
            match client.stream.read(&mut buffer) {
                Ok(0) => {
                    client.done = true;
                    return;
                }
                // What a follower says means nothing.
                Ok(_) if !client.asks() => {}
                Ok(read) => {
                    client.lines.push(&buffer[..read]);
                    self.take_requests(i, clock);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return,
                Err(_) => {
                    client.done = true;
                    return;
                }
            }
        }
    }

    /// Answers the requests of client `i` that came whole.
    fn take_requests(&mut self, i: usize, clock: Clock) {
        while self.clients[i].asks() {
            match self.clients[i].lines.take_next() {
                Ok(Some(Item::Line(line))) => self.answer(i, &line, clock),
                Ok(Some(Item::Picture(picture))) => self.picture_came(i, &picture, clock),
                Ok(None) => break,
                Err(error) => {
                    // Nothing after it can be told apart.
                    self.clients[i].answers(&Told::Error(error.to_string()));
                    self.leaves(i, clock);
                    self.clients[i].ends();
                }
            }
            // Before the next: one that reads no answers is cut off, however
            // many requests came at once.
            self.clients[i].flush(&self.accounts, clock.now);
        }
    }

    fn refuse(&mut self, i: usize, why: impl Into<String>) {
        self.clients[i].answers(&Told::Error(why.into()));
    }

    /// Answers request `line` of client `i`.
    fn answer(&mut self, i: usize, line: &[u8], clock: Clock) {
        let request: Request = match serde_json::from_slice(line) {
            Ok(request) => request,
            Err(error) => return self.refuse(i, format!("not a request: {error}")),
        };
        if self.clients[i].sender.sandboxed {
            match request {
                Request::Send(_) | Request::Withdraw { .. } | Request::Answers => {}
                Request::List(_) => {
                    let why = "an app in a sandbox sends notifications and does not read them";
                    return self.refuse(i, why);
                }
                _ => {
                    let why = "an app in a sandbox sends notifications and changes nothing else";
                    return self.refuse(i, why);
                }
            }
        }
        // The kernel says that root's service opened a desktop's connection,
        // which a program of the person's holds: it speaks for the person,
        // and not for another account.
        if let (Some(desktop), Request::Forget { .. }) = (self.clients[i].desktop(), &request) {
            let why = format!("a desktop speaks for account {} alone", desktop.account);
            return self.refuse(i, why);
        }
        match request {
            Request::Send(send) => self.send(i, send, clock),
            Request::Withdraw { key } => {
                let events = self.accounts.withdraw(&self.clients[i].speaker(), &key, clock);
                self.clients[i].answers(&Told::Done);
                // A program may ask this as often as it likes: where nothing
                // was withdrawn there is nothing more to do.
                if !events.is_empty() {
                    self.happen(events, clock);
                }
            }
            Request::List(list) => self.list(i, list, clock),
            Request::Answers => self.listen(i, clock),
            Request::Desktop { account, session } => {
                self.be_desktop(i, Desktop { account, session }, clock);
            }
            Request::Settings | Request::Set { .. } => self.settings(i, request, clock),
            Request::FollowSettings => self.follow_settings(i, clock),
            Request::Forget { account } => self.forget(i, account, clock),
            Request::Press { .. }
            | Request::Reply { .. }
            | Request::Clear { .. }
            | Request::ClearAll
            | Request::Seen
            | Request::Picture { .. }
            | Request::FullScreen { .. } => match (self.clients[i].desktop(), request) {
                (None, _) => self.refuse(i, "only a desktop's connection may ask this"),
                (Some(desktop), Request::Picture { id }) => self.picture(i, desktop.account, id),
                (Some(desktop), request) => self.person_does(i, desktop, request, clock),
            },
        }
    }

    /// Takes the notification client `i` sends, or has its picture come
    /// first.
    fn send(&mut self, i: usize, send: Box<Send>, clock: Clock) {
        let (sender, mut send) = (self.clients[i].speaker(), send);
        if let Some(desktop) = self.clients[i].desktop() {
            if send.picture.is_some() {
                return self.refuse(i, "a desktop's connection sends no pictures");
            }
            send.to = vec![desktop.account];
            // What cannot wait is for the services that see to it.
            send.urgency = send.urgency.filter(|urgency| *urgency != Urgency::Critical);
        }
        let taken = self.limiter.take(&sender.owner(), clock.now);
        if taken == Taken::First {
            let name = sender.app.as_ref().map_or(&sender.name, |app| &app.id);
            eprintln!(
                "<4>notifyd: refusing notifications from {name} (process {}) for a while: more \
                 than {BURST} in {} seconds",
                sender.process,
                WINDOW.as_secs()
            );
        }
        let refused = if taken == Taken::Yes {
            // Said before the picture comes, where there is one.
            sender.notification(&send, String::new()).err()
        } else {
            Some("too many notifications; try again in a few seconds".into())
        };
        let picture = send.picture;
        match (refused, picture) {
            (None, None) => self.take(i, &send, None, clock),
            (None, Some(picture)) => self.expect_picture(i, Some(send), picture.bytes, clock),
            (Some(why), picture) => {
                self.refuse(i, why);
                let Some(picture) = picture else { return };
                if picture.bytes > PICTURE_MAX {
                    // What comes after so much is not waited for.
                    self.leaves(i, clock);
                    self.clients[i].ends();
                } else if self.clients[i].asks() {
                    self.expect_picture(i, None, picture.bytes, clock);
                }
            }
        }
    }

    /// Has client `i` wait for its turn to send the picture of `send`.
    fn expect_picture(&mut self, i: usize, send: Option<Box<Send>>, bytes: u32, clock: Clock) {
        self.turns += 1;
        let owner = self.clients[i].sender.owner();
        let its = self.clients.iter().filter(|client| client.sender.owner() == owner);
        let last = its.filter_map(|client| Some(client.incoming.as_ref()?.turn)).max();
        // A round has one turn of each sender's, so that whoever asks for
        // many holds up nobody else for more than one.
        let round = last.map_or(self.round, |(round, _)| round + 1);
        let turn = (round, self.turns);
        self.clients[i].incoming = Some(Incoming { send, bytes, turn, waits: true });
        self.clients[i].send_by = None;
        self.give_turns(clock);
    }

    /// Has those who waited longest send their pictures, as many as there
    /// is room for: the clients that may be read again.
    fn give_turns(&mut self, clock: Clock) -> Vec<usize> {
        let waits = |client: &Client| {
            client.incoming.as_ref().filter(|incoming| incoming.waits).map(|incoming| incoming.turn)
        };
        let receives = |client: &&Client| client.incoming.as_ref().is_some_and(|p| !p.waits);
        let mut line: Vec<(Turn, usize)> = self
            .clients
            .iter()
            .enumerate()
            .filter(|(_, client)| !client.done)
            .filter_map(|(i, client)| Some((waits(client)?, i)))
            .collect();
        line.sort_unstable();
        let mut given = Vec::new();
        for ((round, _), i) in line {
            let user = self.clients[i].sender.user;
            let mut receiving = self.clients.iter().filter(receives);
            if receiving.clone().count() == PICTURES_MAX {
                break;
            }
            if receiving.any(|client| client.sender.user == user) {
                continue;
            }
            let client = &mut self.clients[i];
            if let Some(incoming) = &mut client.incoming {
                incoming.waits = false;
                client.lines.expect(incoming.bytes);
                client.send_by = Some(clock.now + REQUEST_TIME);
                self.round = self.round.max(round);
                given.push(i);
            }
        }
        given
    }

    /// Takes the picture that client `i` sent, with its notification.
    fn picture_came(&mut self, i: usize, picture: &[u8], clock: Clock) {
        let client = &mut self.clients[i];
        client.send_by = matches!(client.stage, Stage::Asking).then(|| clock.now + REQUEST_TIME);
        let Some(Incoming { send: Some(send), .. }) = client.incoming.take() else { return };
        if Kind::of(picture) == send.picture.map(|picture| picture.kind) {
            self.take(i, &send, Some(picture), clock);
        } else {
            self.refuse(i, "the picture is no file of the kind it is said to be");
        }
    }

    fn take(&mut self, i: usize, send: &Send, picture: Option<&[u8]>, clock: Clock) {
        match self.accounts.send(&self.clients[i].speaker(), send, picture, clock) {
            Err(why) => self.refuse(i, why),
            Ok((id, events)) => {
                self.clients[i].answers(&Told::Id(id));
                self.happen(events, clock);
            }
        }
    }

    fn list(&mut self, i: usize, list: List, clock: Clock) {
        let client = &self.clients[i];
        let Some(user) = client.sender.user else {
            return self.refuse(i, "the kernel does not say whose program this is");
        };
        if !matches!(client.stage, Stage::Asking) {
            return self.refuse(i, "a list needs a connection of its own");
        }
        let reader = Reader::Program(user);
        let places = self.accounts.list(reader, list.count, clock);
        let client = &mut self.clients[i];
        client.out.pieces.extend(places.into_iter().map(|place| Piece::Kept(reader, place)));
        client.ends();
        if list.follow {
            client.stage = Stage::Follows(reader);
        }
    }

    /// Has client `i` hear what is answered to its sender's notifications,
    /// and first what waited for it.
    fn listen(&mut self, i: usize, clock: Clock) {
        let client = &mut self.clients[i];
        if client.desktop().is_some() {
            return self.refuse(i, "a desktop's connection sends the answers");
        }
        (client.stage, client.send_by) = (Stage::Listens, None);
        client.out.line(&Told::Done);
        for answer in self.waiting.take(&client.sender.owner(), clock.now) {
            client.out.line(&Told::Answer(answer));
        }
        self.tell_who_listens(clock);
    }

    /// Makes client `i` the connection of `desktop`, in the place of an
    /// earlier one, and has it told all there is.
    fn be_desktop(&mut self, i: usize, desktop: Desktop, clock: Clock) {
        let client = &self.clients[i];
        if !client.sender.is_the_system() {
            return self.refuse(i, "only root's programs give a desktop its connection");
        }
        if !matches!(client.stage, Stage::Asking) {
            return self.refuse(i, "a desktop needs a connection of its own");
        }
        for other in 0..self.clients.len() {
            if self.clients[other].desktop() == Some(desktop) {
                self.leaves(other, clock);
                self.clients[other].done = true;
            }
        }
        // The account's other desktops hear what is due first: from here on
        // all count as told what this one is.
        self.happen(Vec::new(), clock);
        let settings = self.accounts.desktop_came(desktop, clock);
        let reader = Reader::Desktop(desktop.account);
        let kept = self.accounts.list(reader, None, clock);
        let listening = self.listening(desktop.account);
        let client = &mut self.clients[i];
        client.out.line(&Told::Settings(Box::new(settings)));
        client.out.line(&Told::Listening(listening.clone()));
        client.out.pieces.extend(kept.into_iter().map(|place| Piece::Kept(reader, place)));
        client.out.line(&Told::Ready);
        (client.stage, client.send_by) = (Stage::Desktop(desktop, listening), None);
    }

    /// Notes that client `i` is a desktop's no more.
    fn leaves(&mut self, i: usize, clock: Clock) {
        if let Some(desktop) = self.clients[i].desktop() {
            self.accounts.desktop_went(desktop, clock);
            self.clients[i].stage = Stage::Ending;
        }
    }

    /// Answers `settings` and `set` for the account client `i` speaks for.
    fn settings(&mut self, i: usize, request: Request, clock: Clock) {
        let client = &self.clients[i];
        let account = client.desktop().map(|desktop| desktop.account).or(client.sender.user);
        let Some(account) = account else {
            return self.refuse(i, "the kernel does not say whose program this is");
        };
        let Request::Set { change } = request else {
            let settings = self.accounts.settings(account, clock);
            return self.clients[i].answers(&Told::Settings(Box::new(settings)));
        };
        self.answers_with(i, clock, |accounts| accounts.set(account, change, clock));
    }

    /// Tells client `i` the settings of its account, from here on each time that
    /// they change.
    fn follow_settings(&mut self, i: usize, clock: Clock) {
        let client = &self.clients[i];
        let account = client.sender.user.filter(|_| matches!(client.stage, Stage::Asking));
        let Some(account) = account else {
            return self.refuse(i, "who follows the settings needs a connection of its own");
        };
        let settings = self.accounts.settings(account, clock);
        let client = &mut self.clients[i];
        client.out.line(&Told::Settings(Box::new(settings.clone())));
        (client.stage, client.send_by) = (Stage::Settings(account, Box::new(settings)), None);
    }

    /// Tells who follows the settings of an account, if they are others than it
    /// was told.
    fn tell_who_follows_settings(&mut self, clock: Clock) {
        for client in self.clients.iter_mut().filter(|client| !client.done) {
            let Stage::Settings(account, told) = &mut client.stage else { continue };
            let settings = self.accounts.settings(*account, clock);
            if **told != settings {
                **told = settings.clone();
                client.out.line(&Told::Settings(Box::new(settings)));
                client.flush(&self.accounts, clock.now);
            }
        }
    }

    /// Answers client `i` with whether `what` was done, and tells of what
    /// came of it.
    fn answers_with(
        &mut self,
        i: usize,
        clock: Clock,
        what: impl FnOnce(&mut Accounts) -> Result<Vec<Event>, String>,
    ) {
        match what(&mut self.accounts) {
            Err(why) => self.refuse(i, why),
            Ok(events) => {
                self.clients[i].answers(&Told::Done);
                self.happen(events, clock);
            }
        }
    }

    /// Does what the person did on `desktop`, client `i`.
    fn person_does(&mut self, i: usize, desktop: Desktop, request: Request, clock: Clock) {
        let account = desktop.account;
        self.answers_with(i, clock, |accounts| match request {
            Request::Press { id, action, activation } => {
                accounts.press(desktop, id, action.as_deref(), activation, clock)
            }
            Request::Reply { id, text } => accounts.reply(desktop, id, &text, clock),
            Request::Clear { ids } => Ok(accounts.clear(account, &ids, clock)),
            Request::ClearAll => Ok(accounts.clear_all(account, clock)),
            Request::FullScreen { on } => {
                accounts.full_screen(desktop, on, clock);
                Ok(Vec::new())
            }
            _ => {
                accounts.seen(account, clock);
                Ok(Vec::new())
            }
        });
    }

    /// Answers a desktop of `account`, client `i`, with the picture of number
    /// `id`.
    fn picture(&mut self, i: usize, account: u32, id: u64) {
        let pieces = &mut self.clients[i].out.pieces;
        let asked = pieces.iter().filter(|piece| matches!(piece, Piece::Picture(..))).count();
        if asked >= ASKED_MAX {
            return self.refuse(i, format!("{ASKED_MAX} pictures wait to be read already"));
        }
        pieces.push_back(Piece::Picture(account, id));
    }

    /// Forgets `account`, with whatever of its is connected.
    fn forget(&mut self, i: usize, account: u32, clock: Clock) {
        if !self.clients[i].sender.is_the_system() {
            return self.refuse(i, "only root has an account forgotten");
        }
        for other in 0..self.clients.len() {
            let client = &self.clients[other];
            let speaks = client.desktop().map(|desktop| desktop.account).or(client.sender.user);
            if other != i && account != ROOT && speaks == Some(account) {
                self.leaves(other, clock);
                self.clients[other].done = true;
            }
        }
        self.answers_with(i, clock, |accounts| {
            accounts.forget(account, clock).map(|()| Vec::new())
        });
    }

    /// The bundles of `account` that listen.
    fn listening(&self, account: u32) -> Vec<String> {
        let listens = |client: &&Client| matches!(client.stage, Stage::Listens) && !client.done;
        let senders = self.clients.iter().filter(listens).map(|client| &client.sender);
        senders::listening(senders, account)
    }

    /// Tells each desktop who listens, if that is another than it was told.
    fn tell_who_listens(&mut self, clock: Clock) {
        for i in 0..self.clients.len() {
            let Some(desktop) = self.clients[i].desktop() else { continue };
            let listening = self.listening(desktop.account);
            let client = &mut self.clients[i];
            if let Stage::Desktop(_, told) = &mut client.stage
                && *told != listening
            {
                told.clone_from(&listening);
                client.out.line(&Told::Listening(listening));
                client.flush(&self.accounts, clock.now);
            }
        }
    }

    /// Tells the connections of `events`, after what is due.
    fn happen(&mut self, events: Vec<Event>, clock: Clock) {
        let due = self.accounts.tick(clock);
        for event in due.into_iter().chain(events) {
            self.tell(event, clock);
        }
        self.tell_who_follows_settings(clock);
    }

    fn tell(&mut self, event: Event, clock: Clock) {
        match event {
            Event::Came(came) => self.tell_of(&came, clock),
            Event::Desktops(account, told) => {
                let theirs =
                    |client: &Client| client.desktop().is_some_and(|d| d.account == account);
                self.tell_each(&told, theirs, clock);
            }
            Event::Closed { ear, id, key } => {
                let hears = |client: &Client| {
                    let listens = matches!(client.stage, Stage::Listens);
                    listens && client.sender.hears(&ear.owner, ear.process)
                };
                self.tell_each(&Told::Closed { id, key }, hears, clock);
            }
            Event::Answered(ear, answer) => {
                let hears = |client: &Client| {
                    let listens = matches!(client.stage, Stage::Listens);
                    listens && client.sender.hears(&ear.owner, ear.process)
                };
                if !self.tell_each(&Told::Answer(answer.clone()), hears, clock) {
                    self.waiting.keep(&ear.owner, answer, clock.now);
                }
            }
        }
    }

    /// Tells `told` to each client that `hears` it; whether one does.
    fn tell_each(&mut self, told: &Told, hears: impl Fn(&Client) -> bool, clock: Clock) -> bool {
        let mut heard = false;
        for client in self.clients.iter_mut().filter(|client| !client.done) {
            if hears(client) {
                client.out.line(told);
                client.flush(&self.accounts, clock.now);
                heard = true;
            }
        }
        heard
    }

    /// Tells those who follow, and the desktops, of what came.
    fn tell_of(&mut self, came: &Came, clock: Clock) {
        for client in self.clients.iter_mut().filter(|client| !client.done) {
            let reader = match client.stage {
                Stage::Desktop(desktop, _) => Reader::Desktop(desktop.account),
                Stage::Follows(reader) => reader,
                _ => continue,
            };
            let Some(note) = came.told_to(reader) else { continue };
            match reader {
                Reader::Desktop(_) => client.out.line(&Told::Notification(Box::new(note))),
                Reader::Program(_) => client.out.line(&note),
            }
            client.flush(&self.accounts, clock.now);
        }
    }

    /// Does what the time asks for, and lets go of the connections and the
    /// stores that are done with.
    fn keep_house(&mut self, clock: Clock) {
        for i in 0..self.clients.len() {
            let client = &mut self.clients[i];
            let late = |by: Option<Instant>| by.is_some_and(|by| by <= clock.now);
            client.done |= late(client.send_by) || late(client.read_by);
            if matches!(&client.stage, Stage::Unnamed(naming) if naming.by <= clock.now) {
                self.named(i, None, clock);
            }
            if self.clients[i].done {
                self.leaves(i, clock);
            }
        }
        self.clients.retain(|client| !client.done);
        loop {
            let given = self.give_turns(clock);
            if given.is_empty() {
                break;
            }
            // The picture may be there already, and make room for the next.
            given.into_iter().for_each(|i| self.take_requests(i, clock));
        }
        self.tell_who_listens(clock);
        self.happen(Vec::new(), clock);
        self.accounts.write(clock.now);
        let used: BTreeSet<u32> = self.clients.iter().flat_map(Client::uses).collect();
        self.accounts.let_go(|account| used.contains(&account));
    }

    /// When there is something to do next, if no connection has anything.
    fn wakes(&self, clock: Clock) -> Option<Instant> {
        let clients = self.clients.iter().flat_map(|client| {
            let naming = match &client.stage {
                Stage::Unnamed(naming) => Some(naming.by),
                _ => None,
            };
            [client.send_by, client.read_by, naming]
        });
        clients.flatten().chain(self.accounts.wakes(clock)).min()
    }

    /// Reads the time zone again, if it was not lately.
    fn read_zone(&mut self, clock: Clock) {
        if clock.now.saturating_duration_since(self.zone_read) < ZONE_TIME {
            return;
        }
        self.zone_read = clock.now;
        // One that does not read is being written, and is read next time.
        if let Ok(zone) = load_zone(None) {
            self.accounts.set_zone(zone);
        }
    }

    /// Serves until SIGTERM.
    ///
    /// # Errors
    ///
    /// When the kernel gives no more of what a service waits with.
    pub fn run(&mut self) -> io::Result<()> {
        let wake = Wake::on_each(&[&STOP])?;
        loop {
            let clock = Clock::read();
            self.keep_house(clock);
            let accepts = self.clients.len() < CLIENTS_MAX;
            let mut fds = vec![PollFd::new(wake.fd(), libc::POLLIN)];
            for door in &self.doors {
                let listener = accepts.then(|| door.listener.as_fd());
                fds.push(PollFd::optional(listener, libc::POLLIN));
            }
            for client in &self.clients {
                // One that is neither read nor written is left out: its end
                // would wake the loop again and again.
                let reads = if client.is_read() { libc::POLLIN } else { 0 };
                let writes = if client.out.pieces.is_empty() { 0 } else { libc::POLLOUT };
                fds.push(match &client.stage {
                    Stage::Unnamed(naming) => PollFd::new(naming.link.as_fd(), libc::POLLIN),
                    _ => {
                        let events = reads | writes;
                        PollFd::optional((events != 0).then(|| client.stream.as_fd()), events)
                    }
                });
            }
            let polled = poll::poll_until(&mut fds, self.wakes(clock));
            let events: Vec<i16> = fds.iter().map(PollFd::revents).collect();
            drop(fds);
            wake.after(&polled, events[0]);
            if STOP.is_set() {
                self.accounts.write_all(Instant::now());
                return Ok(());
            }
            match polled {
                Err(error) if error.kind() != io::ErrorKind::Interrupted => return Err(error),
                Err(_) => continue,
                Ok(_) => {}
            }
            let clock = Clock::read();
            self.read_zone(clock);
            let (doors, clients) = events[1..].split_at(self.doors.len());
            // The clients that were there when poll was called, in order;
            // accepted ones come after them.
            for (i, &revents) in clients.iter().enumerate() {
                self.serve(i, revents, clock);
            }
            for (door, &revents) in doors.iter().enumerate() {
                if revents != 0 {
                    self.accept(door, clock);
                }
            }
        }
    }

    /// Goes on with client `i`, whose descriptor had `revents`.
    fn serve(&mut self, i: usize, revents: i16, clock: Clock) {
        if revents == 0 || self.clients[i].done {
            return;
        }
        if matches!(self.clients[i].stage, Stage::Unnamed(_)) {
            return self.read_name(i, clock);
        }
        if revents & libc::POLLOUT != 0 {
            self.clients[i].flush(&self.accounts, clock.now);
        }
        if revents & !libc::POLLOUT != 0 {
            self.read(i, clock);
        }
    }
}

/// Whether the process at the other end of `stream` is the window server of
/// the account `user`'s desktop. Its keeper is the same program, and authd
/// started that.
fn is_windowd(stream: &UnixStream, user: u32) -> bool {
    let is = started_by::who(stream, user, WINDOWD, &[WINDOWD]);
    is.is_ok_and(|is| is == Is::Theirs)
}

/// Asks bundled which app of the account `user`'s the process at the other
/// end of `stream` is of: whether it, or one of those that started it, is an
/// app's first process. None when it cannot be asked.
fn ask_bundled(stream: &UnixStream, user: u32, now: Instant) -> Option<Naming> {
    let lineage = lineage::of(stream).ok()?;
    let mut question = protocol::Request::Account { uid: user }.line();
    for process in &lineage.processes {
        question += &protocol::Request::RunOf { process: process.number }.line();
    }
    let mut link = sysapi::net::connect_now(Path::new(protocol::SOCKET)).ok()?;
    // A connection takes far more at once than 32 processes' lines.
    link.write_all(question.as_bytes()).ok()?;
    let left = lineage.processes.len();
    Some(Naming { link, came: Vec::new(), left, by: now + NAMING_TIME })
}

#[cfg(test)]
#[path = "serve_tests.rs"]
mod tests;
