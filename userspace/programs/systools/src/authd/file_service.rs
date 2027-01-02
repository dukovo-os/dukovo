// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The file services of the people, docd(8), one for each who is signed in
//! (ADR 1220), and what it asks of authd (`file_work::allow`).
//!
//! authd makes the sockets that a person's programs reach their docd by, in
//! a folder of root's, so that none of them takes docd's place there. It
//! waits on them itself while no docd runs, starts one at the first
//! connection, and hands it all of them ([`Socket::ALL`]). docd ends with the
//! person's last session, however long a program of theirs is left behind.
//!
//! authd may be started again while docd works. The number of each docd's
//! process stands in the same folder: the next authd finds the ones that
//! run by it, takes what they ask as before, and starts no second one beside
//! them, which would have the same files under its hands.

use std::collections::BTreeMap;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::ExitStatus;
use std::time::{Duration, Instant};
use std::{fs, mem};

use accounts::request::Answer;
use accounts::screens::ScreenEvent;
use accounts::{User, rescue};
use file_work::allow::{self, Asked, END_SECONDS, Refused, Running, Socket, Told};
use radix_abi::process::LoginKind;

use super::{Authd, Files, Peer, ai_store, everyone, guest, runs, screens};
use crate::proc::{self, Process};
use crate::{signin, util};

mod check;
mod lines;
pub(super) mod words;
mod work;
mod write;

pub(super) use words::{FOR_EVERYONE, NAME_MAX, clean, quoted};
pub(super) use work::{CHECK_OPTION, check_and_run};
pub(super) use write::{WRITE_OPTION, check_and_write};

/// The folder of the folders with the sockets, [`allow::folder`].
pub(super) const FOLDER: &str = "/system/live/authd/files";

/// The file in a person's folder that has the number of their docd's
/// process.
const NOTE: &str = "docd";

/// A docd that ended sooner than this after its start did nothing.
const SOON: Duration = Duration::from_secs(10);

/// The longest rest after such an end: the first is a second, and each next
/// one in a row twice as long.
const REST_MAX: Duration = Duration::from_secs(30);

/// How often authd looks for the end of what is no child of its own.
const LOOK_AGAIN: Duration = Duration::from_secs(5);

/// How soon after the last time sessiond is told again of work that holds a
/// sign-out.
const TELL_AGAIN: Duration = Duration::from_secs(1);

/// The file services.
#[derive(Default)]
pub(super) struct FileServices {
    /// By their people's numbers.
    of: BTreeMap<u32, Service>,
    /// The people signed in before authd started, with the first process of
    /// each session, which is not in [`Authd::sessions`].
    before: Vec<(u32, u64)>,
    /// When authd looks at those again.
    look: Option<Instant>,
}

/// The file service of one person.
struct Service {
    name: String,
    /// Its sockets, in the order of [`Socket::ALL`]. None while a docd that
    /// an earlier authd started has them.
    listeners: Option<Vec<UnixListener>>,
    docd: Option<Docd>,
    /// How many ended soon after their start, in a row, and until when none
    /// is started.
    short: u32,
    rest: Option<Instant>,
    /// What docd says it does.
    running: Option<Running>,
    /// What sessiond was told of that: for which screen session, and when.
    told: Option<(u64, Running)>,
    told_at: Option<Instant>,
}

/// A docd that runs.
struct Docd {
    process: u64,
    /// Whether it is authd's own child, whose end authd hears and which it
    /// can kill.
    child: bool,
    started: Instant,
    /// The connection it serves by, for what authd tells it.
    link: Option<UnixStream>,
    /// Until when it has to have ended, once it was told to.
    ends: Option<Instant>,
    /// When authd looks whether it still runs, if it is no child.
    look: Instant,
}

impl Docd {
    fn new(process: u64, child: bool, now: Instant) -> Docd {
        Docd { process, child, started: now, link: None, ends: None, look: now }
    }

    /// Has it end, and kills it once its time is over. One that never asked
    /// to serve has nothing to finish.
    fn end(&mut self, now: Instant) {
        if let Some(by) = self.ends {
            if by <= now {
                self.kill();
            }
            return;
        }
        self.ends = Some(now + Duration::from_secs(END_SECONDS));
        let told = self.link.as_mut().map(|link| file_work::lines::write(link, &Told::End));
        if !matches!(told, Some(Ok(()))) {
            self.kill();
        }
    }

    /// Kills it, if it is authd's to kill: the kernel lets a program signal
    /// none but those below it and beside it.
    fn kill(&self) {
        if self.child
            && let Ok(process) = i32::try_from(self.process)
        {
            // It may have ended just now.
            let _ = sysapi::process::kill(process, libc::SIGKILL);
        }
    }
}

impl Service {
    fn new(name: &str, listeners: Option<Vec<UnixListener>>) -> Service {
        Service {
            name: name.to_owned(),
            listeners,
            docd: None,
            short: 0,
            rest: None,
            running: None,
            told: None,
            told_at: None,
        }
    }

    /// Whether authd waits for a connection to start docd at.
    fn waits(&self, now: Instant) -> bool {
        self.docd.is_none() && self.rest.is_none_or(|until| until <= now)
    }

    /// Its docd ended, or could not be started, after it ran for `ran`.
    fn ended(&mut self, ran: Duration, now: Instant) {
        let was_told = self.docd.take().is_some_and(|docd| docd.ends.is_some());
        self.running = None;
        if was_told || ran >= SOON {
            (self.short, self.rest) = (0, None);
            return;
        }
        let rest = Duration::from_secs(1 << self.short.min(5)).min(REST_MAX);
        (self.short, self.rest) = (self.short + 1, Some(now + rest));
        // Whoever waits hears that nobody comes: their connections go with
        // the sockets, and the next docd gets others. None is taken from
        // these, since docd had them too: a program of the person's that
        // got hold of one could have authd wait there for good.
        self.listeners = None;
    }

    /// What sessiond is to be told for the person's screen session `screen`,
    /// if anything, or when to ask again. `held` is whether signing out of
    /// it ends the work.
    fn tell(&mut self, screen: Option<u64>, held: bool, now: Instant) -> Telling {
        let Some(number) = screen else {
            self.told = None;
            return Telling::Nothing;
        };
        let work = self.running.filter(|_| held).map(|work| (number, work));
        if work == self.told {
            return Telling::Nothing;
        }
        let due = self.told_at.map(|at| at + TELL_AGAIN).filter(|&due| due > now);
        // That there is nothing left to wait for is told at once.
        if let Some(due) = due.filter(|_| work.is_some()) {
            return Telling::Later(due);
        }
        (self.told, self.told_at) = (work, Some(now));
        // Numbers always have a form in JSON.
        let work = work.and_then(|(_, work)| serde_json::to_string(&work).ok());
        Telling::Now(ScreenEvent::Working { number, work })
    }
}

/// What [`Service::tell`] says is to be done.
#[derive(Debug, PartialEq, Eq)]
enum Telling {
    Nothing,
    Later(Instant),
    Now(ScreenEvent),
}

impl FileServices {
    /// The sockets authd waits on, with the people whose they are.
    pub(super) fn waiting(&self, now: Instant) -> Vec<(u32, &UnixListener)> {
        let waits = self.of.iter().filter(|(_, service)| service.waits(now));
        let sockets = waits.flat_map(|(&uid, service)| {
            service.listeners.iter().flatten().map(move |listener| (uid, listener))
        });
        sockets.collect()
    }

    /// Whether the person `uid` has one: from their first session until it
    /// ended after their last.
    pub(super) fn has(&self, uid: u32) -> bool {
        self.of.contains_key(&uid)
    }

    /// Has sessiond, which connected again, told of all work once more.
    pub(super) fn tell_again(&mut self) {
        for service in self.of.values_mut() {
            (service.told, service.told_at) = (None, None);
        }
    }

    /// The service whose docd is the process at the other end of a
    /// connection.
    fn of_docd(&mut self, peer: Peer) -> Option<&mut Service> {
        let service = self.of.get_mut(&peer.user)?;
        let is_docd = service.docd.as_ref().is_some_and(|docd| docd.process == peer.process);
        is_docd.then_some(service)
    }

    /// Looks, when it is time, which sessions from before authd's start
    /// have ended. Returns when to look again.
    fn look_at_earlier(&mut self, now: Instant) -> Option<Instant> {
        if self.before.is_empty() {
            return None;
        }
        let due = self.look.filter(|&at| at > now).unwrap_or_else(|| {
            self.before.retain(|&(uid, first)| runs(first, uid));
            now + LOOK_AGAIN
        });
        self.look = Some(due);
        self.look
    }
}

/// Whether process `number` runs, for the account `uid`.
fn runs(number: u64, uid: u32) -> bool {
    proc::process(number).is_ok_and(|process| process.user == uid && !process.zombie())
}

/// The people with a session among `processes`, each with its first
/// process: at a console, on the screen, over SSH or in the web console.
fn sessions_among(processes: &[Process]) -> Vec<(u32, u64)> {
    use LoginKind::{Console, Screen, Ssh, Web};
    let is_first = |process: &&Process| {
        process.login == process.number
            && !process.zombie()
            && matches!(process.login_kind, Some(Console | Screen | Ssh | Web))
    };
    processes.iter().filter(is_first).map(|process| (process.user, process.number)).collect()
}

/// Makes the sockets of `user`'s docd, in place of those that are there.
fn bind(user: &User) -> io::Result<Vec<UnixListener>> {
    for folder in [allow::folder(user.uid), allow::apps_folder(user.uid)] {
        match fs::DirBuilder::new().mode(0o755).create(&folder) {
            Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
            _ => {}
        }
    }
    let bound = |socket: Socket| {
        let listener = bind_at(&socket.path(user.uid), user)?;
        if socket == Socket::Apps {
            // The first app connects before there is a docd to ask for it.
            sysapi::lineage::keep(&listener)?;
        }
        Ok(listener)
    };
    Socket::ALL.into_iter().map(bound).collect()
}

/// Makes the socket of `user`'s at `path`.
fn bind_at(path: &str, user: &User) -> io::Result<UnixListener> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    // Root's alone until here, as nobody else may write to it.
    std::os::unix::fs::lchown(path, Some(user.uid), Some(user.gid))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// The number of the docd of the account `uid` by the note in its folder,
/// if that still runs.
fn noted(uid: u32) -> Option<u64> {
    let note = fs::read_to_string(Path::new(&allow::folder(uid)).join(NOTE)).ok()?;
    note.trim_end().parse().ok().filter(|&number| runs(number, uid))
}

fn remove_folder(uid: u32) {
    let folder = allow::folder(uid);
    if let Err(err) = fs::remove_dir_all(&folder)
        && err.kind() != io::ErrorKind::NotFound
    {
        eprintln!("authd: cannot remove {folder}: {}", util::strip_os_error(&err));
    }
}

impl Authd {
    /// Finds, as authd starts, the file services and the sessions that an
    /// earlier authd left. [`FOLDER`] is there.
    pub(super) fn find_file_services(&mut self) {
        let Ok(files) = Files::read() else { return };
        let now = Instant::now();
        self.file_services.before = sessions_among(&proc::processes().unwrap_or_default());
        let folders = fs::read_dir(FOLDER).into_iter().flatten().flatten();
        let left = folders.filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok());
        for uid in left {
            let user = files.users.entries().find(|user| user.uid == uid);
            let Some((user, process)) = user.zip(noted(uid)) else {
                remove_folder(uid);
                continue;
            };
            eprintln!("authd: the file service of {} runs, process {process}", user.name);
            let mut service = Service::new(&user.name, None);
            service.docd = Some(Docd::new(process, false, now));
            self.file_services.of.insert(uid, service);
        }
        let before = self.file_services.before.clone();
        for user in files.users.entries().filter(|u| before.iter().any(|(uid, _)| *uid == u.uid)) {
            self.open_file_service(user);
        }
    }

    /// Makes what the programs of a session of `user`'s find in their view:
    /// the sockets of their file service, and their served folders. Each way
    /// to sign in does this before the first of the programs starts.
    pub(super) fn open_for_session(&mut self, user: &User) {
        self.open_file_service(user);
        self.open_served_folders(user);
    }

    /// Makes the sockets of `user`'s file service, if there are none.
    fn open_file_service(&mut self, user: &User) {
        if !user.is_person() || rescue::is_rescue() || self.file_services.of.contains_key(&user.uid)
        {
            return;
        }
        if let Err(err) = ai_store::make_own(Path::new(allow::STATE), user) {
            // Their files are found without an index, only slower.
            let folder = allow::state(user.uid);
            eprintln!("authd: cannot make {folder}: {}", util::strip_os_error(&err));
        }
        match bind(user) {
            Ok(listeners) => {
                let service = Service::new(&user.name, Some(listeners));
                self.file_services.of.insert(user.uid, service);
                self.write_shared_for(user);
            }
            // They sign in all the same.
            Err(err) => eprintln!(
                "authd: the sockets in {} cannot be made: {}",
                allow::folder(user.uid),
                util::strip_os_error(&err)
            ),
        }
    }

    /// Starts the file service of the person `uid`, to whom a program of
    /// theirs has connected, by one socket or by several at once.
    pub(super) fn start_file_service(&mut self, uid: u32, now: Instant) {
        if self.file_services.of.get(&uid).is_none_or(|service| !service.waits(now)) {
            return;
        }
        let started = self.started_file_service(uid);
        let Some(service) = self.file_services.of.get_mut(&uid) else { return };
        match started {
            Ok(process) => {
                eprintln!("authd: started the file service of {}, process {process}", service.name);
                service.docd = Some(Docd::new(process, true, now));
                let note = Path::new(&allow::folder(uid)).join(NOTE);
                if let Err(err) = fs::write(&note, format!("{process}\n")) {
                    // An authd started again would start a second one.
                    let err = util::strip_os_error(&err);
                    eprintln!("authd: cannot write {}: {err}", note.display());
                }
            }
            Err(why) => {
                eprintln!("authd: {why}");
                service.ended(Duration::ZERO, now);
            }
        }
    }

    fn started_file_service(&mut self, uid: u32) -> Result<u64, String> {
        let names = self.names.ok_or("authd holds no names capability to start docd with")?;
        let files = Files::read()?;
        let user = files.users.entries().find(|user| user.uid == uid);
        let user = user.ok_or_else(|| format!("user {uid}, who asks for docd, has no account"))?;
        let groups = guest::other_groups(&files, user);
        if groups.contains(&accounts::EVERYONE_GROUP)
            && let Err(err) = everyone::make_trash(user)
        {
            let err = util::strip_os_error(&err);
            eprintln!("authd: the Trash of {} for shared files: {err}", user.name);
        }
        let domain = self.people.of(user);
        signin::start_file_service(names, user, &groups, domain)
    }

    /// Whether the process that ended was a file service of authd's own.
    pub(super) fn file_service_ended(
        &mut self,
        process: i32,
        ended: ExitStatus,
        now: Instant,
    ) -> bool {
        let is_it = |docd: &Docd| docd.child && u64::try_from(process) == Ok(docd.process);
        let mut services = self.file_services.of.values_mut();
        let Some(service) = services.find(|service| service.docd.as_ref().is_some_and(is_it))
        else {
            return false;
        };
        let started = service.docd.as_ref().map_or(now, |docd| docd.started);
        eprintln!("authd: the file service of {} ended: {ended}", service.name);
        service.ended(now.saturating_duration_since(started), now);
        true
    }

    /// Ends the file services of those with no session left, and tells
    /// sessiond which work holds a sign-out. Returns when to come back.
    pub(super) fn keep_file_services(&mut self, now: Instant) -> Option<Instant> {
        let mut next = self.file_services.look_at_earlier(now);
        let mut later = |at: Instant| next = Some(next.map_or(at, |next| next.min(at)));
        let mut events = Vec::new();
        let mut services = mem::take(&mut self.file_services.of);
        services.retain(|&uid, service| {
            // What is no child is looked for.
            if let Some(docd) = service.docd.as_mut().filter(|docd| !docd.child) {
                if docd.look <= now {
                    docd.look = now + LOOK_AGAIN;
                    if !runs(docd.process, uid) {
                        eprintln!("authd: the file service of {} ended", service.name);
                        service.ended(SOON, now);
                    }
                }
                service.docd.iter().for_each(|docd| later(docd.look));
            }
            let screen = self.screens.of(uid).map(|screen| screen.number);
            let elsewhere = self.signed_in_elsewhere(uid);
            if screen.is_none() && !elsewhere {
                let Some(docd) = &mut service.docd else {
                    remove_folder(uid);
                    return false;
                };
                docd.end(now);
                docd.ends.filter(|&by| by > now).into_iter().for_each(&mut later);
                return true;
            }
            if service.listeners.is_none() && service.waits(now) {
                // The one that had the sockets ended.
                match bind_for(uid) {
                    Ok(listeners) => service.listeners = Some(listeners),
                    Err(why) => {
                        eprintln!("authd: {why}");
                        service.rest = Some(now + REST_MAX);
                    }
                }
            }
            service.rest.filter(|&until| until > now).into_iter().for_each(&mut later);
            match service.tell(screen, !elsewhere, now) {
                Telling::Nothing => {}
                Telling::Later(at) => later(at),
                Telling::Now(event) => events.push(event),
            }
            true
        });
        self.file_services.of = services;
        for event in events {
            self.tell_screen_events(&event);
        }
        next
    }

    /// Whether the person `uid` has a session but the one on the screen.
    fn signed_in_elsewhere(&self, uid: u32) -> bool {
        let here = |session: &super::Session| {
            session.number == uid && session.is_signed_in() && session.terminal != screens::TERMINAL
        };
        let screen = self.screens.of(uid).map(|screen| screen.number);
        self.sessions.values().any(here)
            || self
                .file_services
                .before
                .iter()
                .any(|&(of, first)| of == uid && Some(first) != screen)
    }

    /// What the file service at the other end of client `i` asks: `asked`,
    /// with the person's `password` once the prompt has it. None while the
    /// answer has to wait.
    pub(super) fn files(
        &mut self,
        i: usize,
        files: &Files,
        asked: &str,
        password: Option<&[u8]>,
        peer: Peer,
        now: Instant,
    ) -> Option<(Answer, Instant)> {
        let refused = |why: Refused| Some((Answer::Refused(why.write()), now));
        let Some(service) = self.file_services.of_docd(peer) else {
            let why = "only the file service that authd started for a person asks this";
            return refused(Refused::Failed(why.into()));
        };
        match serde_json::from_str(asked) {
            Ok(Asked::Serve) => {
                let stream = &self.clients[i].stream;
                match service.serve(stream, peer.user, now) {
                    Ok(sockets) => {
                        self.clients[i].answer_fds = sockets;
                        Some((Answer::Done(String::new()), now))
                    }
                    Err(why) => refused(Refused::Failed(why)),
                }
            }
            Ok(Asked::Running(running)) => {
                if running.is_some_and(|running| !running.is_sound()) {
                    return refused(Refused::Unclear("more than all of it is done".into()));
                }
                service.running = running;
                Some((Answer::Done(String::new()), now))
            }
            Ok(Asked::Allow { program }) => {
                self.allow(i, files, (asked, program, None), password, peer, now)
            }
            Ok(Asked::Write { program, write }) => {
                self.allow(i, files, (asked, program, Some(*write)), password, peer, now)
            }
            Ok(Asked::Bundled) => match runs::to_bundled_for(peer.user) {
                Ok(connection) => {
                    self.clients[i].answer_fds = vec![connection];
                    Some((Answer::Done(String::new()), now))
                }
                Err(why) => refused(Refused::Failed(why)),
            },
            Ok(Asked::Shared(news)) => Some((self.shares(files, peer.user, news, now), now)),
            Err(err) => refused(Refused::Unclear(err.to_string())),
        }
    }
}

impl Service {
    /// Gives docd, at the other end of `stream`, its sockets, and keeps the
    /// connection to tell it when to end.
    fn serve(
        &mut self,
        stream: &UnixStream,
        uid: u32,
        now: Instant,
    ) -> Result<Vec<OwnedFd>, String> {
        let listeners = match self.listeners.take() {
            Some(listeners) => listeners,
            // The ones it had are out of authd's reach.
            None => bind_for(uid)?,
        };
        let failed = |err: io::Error| format!("its sockets: {}", util::strip_os_error(&err));
        let given: io::Result<Vec<OwnedFd>> =
            listeners.iter().map(|one| one.as_fd().try_clone_to_owned()).collect();
        self.listeners = Some(listeners);
        let sockets = given.map_err(failed)?;
        let link = stream.try_clone().map_err(failed)?;
        if let Some(docd) = &mut self.docd {
            // One that is to end is told so again, by this connection.
            (docd.link, docd.ends, docd.look) = (Some(link), None, now);
        }
        Ok(sockets)
    }
}

/// [`bind`], for the account `uid`.
fn bind_for(uid: u32) -> Result<Vec<UnixListener>, String> {
    let files = Files::read()?;
    let user = files.users.entries().find(|user| user.uid == uid);
    let user = user.ok_or_else(|| format!("user {uid} has no account"))?;
    bind(user).map_err(|err| {
        let folder = allow::folder(uid);
        format!("the sockets in {folder} cannot be made: {}", util::strip_os_error(&err))
    })
}

#[cfg(test)]
mod tests;
