// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders that a program serves in one person's view, `/network` first
//! among them (ADR 1231, `file_work::served`).
//!
//! A folder is a FUSE filesystem on a mount in no tree (ADR 0619), whose
//! root authd puts in each view that it builds for the person: nobody else
//! has a way to it. authd holds the connection beside whichever server
//! answers on it, so that the folder outlives each of them. While none runs
//! authd waits on the connection and on the socket, starts one when either
//! has something, and fails the calls that the last one took with it if it
//! did not end in peace.
//!
//! An authd that is started again makes new folders, for the views that are
//! built from then on. The last one's server of `/network` goes on for the
//! views that have it and ends with them, without the person's keyring. That
//! of `/phones` ends, so that its phones can be given again.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::ExitStatus;
use std::time::{Duration, Instant};
use std::{fs, mem};

use accounts::{User, rescue};
use file_work::allow;
use file_work::lines;
use file_work::served::{END_SECONDS, Folder, Told};
use file_work::shared::Off;
use radix_abi::{directory, startup};

use super::{Authd, Files, guest, managing};
use crate::sys::SYS;
use crate::{signin, util};

mod asked;
mod connection;
mod phones;

/// A server that ended sooner than this after its start did nothing.
const SOON: Duration = Duration::from_secs(10);

/// The longest rest after such an end: the first is a second, and each next
/// one in a row twice as long.
const REST_MAX: Duration = Duration::from_secs(30);

/// The served folders of the people who are signed in.
#[derive(Default)]
pub(super) struct ServedFolders {
    of: BTreeMap<(u32, Folder), Served>,
    /// The readers of SSH keys that run, by their processes, each with its
    /// person's account.
    readers: BTreeMap<i32, u32>,
    pub(super) phones: phones::Phones,
}

/// One folder of one person's.
struct Served {
    person: String,
    connection: File,
    /// Its socket. None while the last server's is not to be used again.
    listener: Option<UnixListener>,
    server: Option<Server>,
    /// How many servers it had.
    servers: u64,
    /// How many of them ended soon after their start, in a row, and until
    /// when none is started.
    short: u32,
    rest: Option<Instant>,
}

/// A program that serves a folder, a child of authd's.
struct Server {
    process: i32,
    started: Instant,
    link: UnixStream,
    /// Until when it has to have ended, once it was told to.
    ends: Option<Instant>,
    /// Whether what it says is listened to, and the part of a question that
    /// came with the descriptor of it.
    is_heard: bool,
    heard: Vec<u8>,
    given: Vec<OwnedFd>,
}

/// What of a folder authd waits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Waits {
    /// A look into it.
    Connection,
    /// A program that connects to its socket.
    Socket,
    /// A question of its server's.
    Link,
}

/// Whom a server runs as.
struct Account {
    names: u32,
    user: User,
    groups: Vec<u32>,
    domain: Option<u32>,
}

impl Account {
    fn whom(&self) -> signin::served::Whom<'_> {
        signin::served::Whom {
            names: self.names,
            user: &self.user,
            groups: &self.groups,
            domain: self.domain,
        }
    }
}

impl Server {
    /// The server of `folder` that is `process`, started `now`, with authd's
    /// end of its link.
    fn new(process: i32, link: UnixStream, folder: Folder, now: Instant) -> Server {
        Server {
            process,
            started: now,
            link,
            ends: None,
            is_heard: folder == Folder::Network,
            heard: Vec::new(),
            given: Vec::new(),
        }
    }

    /// Tells it `what`. One that does not take it is of no use.
    fn tell(&self, what: &Told) {
        let mut line = Vec::new();
        let told = lines::write(&mut line, what).and_then(|()| (&self.link).write_all(&line));
        // It can hold a password.
        accounts::wipe(&mut line);
        if told.is_err() {
            self.kill();
        }
    }

    /// Has it end, and kills it once its time is over.
    fn end(&mut self, now: Instant) {
        match self.ends {
            Some(by) if by <= now => self.kill(),
            Some(_) => {}
            None => {
                self.ends = Some(now + Duration::from_secs(END_SECONDS));
                self.tell(&Told::End);
            }
        }
    }

    fn kill(&self) {
        // It may have ended just now.
        let _ = sysapi::process::kill(self.process, libc::SIGKILL);
    }
}

impl Served {
    /// Makes `folder` for `user`, with its place in the views that are
    /// built from here on.
    fn make(user: &User, folder: Folder) -> io::Result<Served> {
        let connection = File::options().read(true).write(true).open("/devices/fuse")?;
        let slot = sysapi::kernel::slot_of(&connection);
        let root = sysapi::kernel::new_descriptor(|to| {
            directory::serve_fuse(&SYS, startup::SLOT_ROOT, slot, to, 0)
        });
        let root = root.map_err(sysapi::kernel::io_error)?;
        connection::begin(&connection, &root, (user.uid, user.gid))?;
        let listener = bind(user, folder)?;
        signin::served::place(user.uid, folder.name(), root);
        let (server, rest) = (None, None);
        let person = user.name.clone();
        Ok(Served {
            person,
            connection,
            listener: Some(listener),
            server,
            servers: 0,
            short: 0,
            rest,
        })
    }

    fn rests(&self, now: Instant) -> bool {
        self.rest.is_some_and(|until| until > now)
    }

    /// Its server ended, or could not be started, after it ran for `ran`.
    /// `in_peace` when it ended by itself with nothing left to do.
    fn ended(&mut self, ran: Duration, in_peace: bool, now: Instant) -> io::Result<()> {
        self.server = None;
        if in_peace {
            (self.short, self.rest) = (0, None);
        } else {
            // Who waits at its socket hears that nobody comes, and the next
            // server gets another socket.
            self.listener = None;
            if ran >= SOON {
                (self.short, self.rest) = (0, None);
            } else {
                let rest = Duration::from_secs(1 << self.short.min(5)).min(REST_MAX);
                (self.short, self.rest) = (self.short + 1, Some(now + rest));
            }
        }
        // What the server was asked and did not answer.
        connection::resend(&self.connection)
    }
}

/// Makes the socket of `user`'s `folder`, in place of one that is there.
fn bind(user: &User, folder: Folder) -> io::Result<UnixListener> {
    match fs::DirBuilder::new().mode(0o755).create(allow::folder(user.uid)) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
        _ => {}
    }
    let path = folder.socket(user.uid);
    remove_socket(&path)?;
    let listener = UnixListener::bind(&path)?;
    // Root's alone until here, as nobody else may write to it.
    std::os::unix::fs::lchown(&path, Some(user.uid), Some(user.gid))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

fn remove_socket(path: &str) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

impl ServedFolders {
    /// What authd waits on now, in order. While a folder rests its calls
    /// are taken all the same, to fail them.
    pub(super) fn waiting(&self) -> Vec<((u32, Folder), Waits, BorrowedFd<'_>)> {
        let all = self.of.iter().flat_map(|(&which, served)| {
            if let Some(server) = &served.server {
                let link = server.is_heard.then(|| (which, Waits::Link, server.link.as_fd()));
                return [link, None];
            }
            let listener = served.listener.as_ref().filter(|_| served.rest.is_none());
            let socket = listener.map(|listener| (which, Waits::Socket, listener.as_fd()));
            [Some((which, Waits::Connection, served.connection.as_fd())), socket]
        });
        all.flatten().collect()
    }
}

impl Authd {
    /// Makes the served folders of `user`, those that are not there.
    pub(super) fn open_served_folders(&mut self, user: &User) {
        if !user.is_person() || rescue::is_rescue() {
            return;
        }
        // Read at sign-in alone: a folder that is there stays until the
        // person's last session ends.
        let no_network = managing::off_for(user.uid).contains(&Off::Connecting);
        for folder in Folder::ALL {
            if folder == Folder::Network && no_network {
                continue;
            }
            let which = (user.uid, folder);
            if self.served.of.contains_key(&which) {
                continue;
            }
            match Served::make(user, folder) {
                Ok(served) => drop(self.served.of.insert(which, served)),
                // They sign in all the same.
                Err(err) => eprintln!(
                    "authd: {} cannot be made for {}: {}",
                    folder.path(),
                    user.name,
                    util::strip_os_error(&err)
                ),
            }
        }
        // A phone may have waited for them to have a folder.
        self.served.phones.look(Instant::now());
    }

    /// Makes the served folders of the people who were signed in before
    /// authd started, for the programs that start from here on.
    pub(super) fn open_served_folders_of_earlier(&mut self) {
        let Ok(files) = Files::read() else { return };
        let there = |user: &&User| self.file_services.has(user.uid);
        let users: Vec<User> = files.users.entries().filter(there).cloned().collect();
        users.iter().for_each(|user| self.open_served_folders(user));
    }

    /// Something came that authd waited on for the folder `which`.
    pub(super) fn served_folder_asked(&mut self, which: (u32, Folder), waits: Waits, now: Instant) {
        if waits == Waits::Link {
            return self.network_server_asked(which.0);
        }
        let Some(served) = self.served.of.get_mut(&which) else { return };
        if waits == Waits::Connection && served.rests(now) {
            if let Err(err) = connection::fail_waiting(&served.connection) {
                self.give_up_served(which, &err);
            }
            return;
        }
        if served.server.is_none() {
            self.start_server(which, now);
        }
    }

    fn start_server(&mut self, which: (u32, Folder), now: Instant) {
        let started = self.started_server(which);
        let Some(served) = self.served.of.get_mut(&which) else { return };
        let (path, person) = (which.1.path(), &served.person);
        match started {
            Ok((process, link)) => {
                eprintln!("authd: started the server of {path} for {person}, process {process}");
                served.servers += 1;
                served.server = Some(Server::new(process, link, which.1, now));
            }
            Err(why) => {
                eprintln!("authd: {path} has no server for {person}: {why}");
                if let Err(err) = served.ended(Duration::ZERO, false, now) {
                    self.give_up_served(which, &err);
                }
            }
        }
    }

    /// Whom a server of the account `uid` runs as.
    fn server_account(&mut self, uid: u32) -> Result<Account, String> {
        let names = self.names.ok_or("authd holds no names capability")?;
        let files = Files::read()?;
        let user = files.users.entries().find(|user| user.uid == uid);
        let user = user.ok_or_else(|| format!("user {uid} has no account"))?;
        let domain = self.people.of(user);
        Ok(Account { names, user: user.clone(), groups: guest::other_groups(&files, user), domain })
    }

    fn started_server(&mut self, which: (u32, Folder)) -> Result<(i32, UnixStream), String> {
        let (uid, folder) = which;
        let account = self.server_account(uid)?;
        let served = self.served.of.get(&which).ok_or("the folder is gone")?;
        let listener = served.listener.as_ref().ok_or("it has no socket")?;
        let failed = |err: io::Error| util::strip_os_error(&err);
        let (link, theirs) = UnixStream::pair().map_err(failed)?;
        // A server that does not read what it is told holds authd up at
        // nothing.
        link.set_nonblocking(true).map_err(failed)?;
        let process = signin::served::start(&signin::served::Start {
            whom: account.whom(),
            folder,
            before: served.servers,
            connection: served.connection.as_fd(),
            listener: listener.as_fd(),
            link: theirs.as_fd(),
        })?;
        let process = i32::try_from(process).map_err(|err| err.to_string())?;
        Ok((process, link))
    }

    /// Whether the process that ended was a server of authd's.
    pub(super) fn server_ended(&mut self, process: i32, ended: ExitStatus, now: Instant) -> bool {
        if let Some(uid) = self.served.readers.remove(&process) {
            if !ended.success() {
                eprintln!("authd: the reader of the SSH keys of user {uid} ended: {ended}");
            }
            return true;
        }
        let is_it = |served: &Served| served.server.as_ref().is_some_and(|s| s.process == process);
        let Some((&which, served)) = self.served.of.iter_mut().find(|(_, served)| is_it(served))
        else {
            return false;
        };
        let (path, person) = (which.1.path(), &served.person);
        let server = served.server.as_ref();
        let ran = server.map_or(SOON, |server| now.saturating_duration_since(server.started));
        let told = server.is_some_and(|server| server.ends.is_some());
        let in_peace = ended.success() && !told && ran >= SOON;
        if !in_peace {
            eprintln!("authd: the server of {path} for {person} ended: {ended}");
        }
        if let Err(err) = served.ended(ran, in_peace, now) {
            self.give_up_served(which, &err);
        }
        if which.1 == Folder::Phones {
            self.served.phones.server_gone(which.0, now);
        }
        true
    }

    /// Takes the folder `which` away, whose connection failed: the calls in
    /// it fail, and so do all later ones.
    fn give_up_served(&mut self, which: (u32, Folder), err: &io::Error) {
        let (uid, folder) = which;
        let Some(served) = self.served.of.remove(&which) else { return };
        let why = util::strip_os_error(err);
        eprintln!("authd: {} of {} is gone: {why}", folder.path(), served.person);
        signin::served::take_away(uid, folder.name());
        let _ = remove_socket(&folder.socket(uid));
    }

    /// Ends the served folders of those with no session left. Returns when
    /// to come back.
    pub(super) fn keep_served_folders(&mut self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut later = |at: Instant| next = Some(next.map_or(at, |next| next.min(at)));
        let mut all = mem::take(&mut self.served.of);
        all.retain(|&(uid, folder), served| {
            // The file service ends first, which may still write into one.
            let over = !self.file_services.has(uid);
            if let Some(server) = &mut served.server
                && (over || server.ends.is_some())
            {
                server.end(now);
                server.ends.filter(|&by| by > now).into_iter().for_each(&mut later);
                return true;
            }
            if over {
                signin::served::take_away(uid, folder.name());
                let _ = remove_socket(&folder.socket(uid));
                return false;
            }
            if served.rests(now) {
                served.rest.into_iter().for_each(&mut later);
                return true;
            }
            served.rest = None;
            if served.listener.is_none() {
                match bind_for(uid, folder) {
                    Ok(listener) => served.listener = Some(listener),
                    Err(why) => {
                        eprintln!("authd: the socket {}: {why}", folder.socket(uid));
                        served.rest = Some(now + REST_MAX);
                        later(now + REST_MAX);
                    }
                }
            }
            true
        });
        self.served.of = all;
        next.into_iter().chain(self.keep_phones(now)).min()
    }
}

/// [`bind`], for the account `uid`.
fn bind_for(uid: u32, folder: Folder) -> Result<UnixListener, String> {
    let files = Files::read()?;
    let user = files.users.entries().find(|user| user.uid == uid);
    let user = user.ok_or_else(|| format!("user {uid} has no account"))?;
    bind(user, folder).map_err(|err| util::strip_os_error(&err))
}
