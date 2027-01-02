// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The permissions that a person is asked for while an app runs (ADR 1270):
//! where each stands for a run, and the link on which windowd(8), which asks
//! the person, hears it and says their answers
//! ([`at_use`](manifest::bundle::permissions::at_use)).
//!
//! **Who is on the link.** windowd runs as the person, so the number of their
//! account says nothing. bundled takes the link only from the window server
//! of a screen session, which authd(8) started and no program of the
//! person's reaches (ADR 1120): the kernel says so of the process that
//! connects ([`started_by`]). A program that runs windowd's file itself is
//! refused, and so is the window server of a desktop that a person started at
//! a console with desktop(1), where any program of theirs can pass for an app.
//!
//! **Whose a permission is.** windowd names the process at the other end of
//! an app's connection. Which app that is, what its manifest asks for and
//! what the person said are looked up here, by the run that authd started
//! ([`runs`]). A process that is no such run has nothing.
//!
//! **Where the answers are.** A yes and a no that last are grants, as every
//! other permission's ([`grants`]). What holds for one run is kept with the
//! run, and ends with it, or as the session locks. An answer counts only
//! while the permission was not asked about: a card that was up while the
//! person decided in Settings changes nothing.
//!
//! When an app is refused what it was allowed, look for `bundled:` in the
//! audit log: each answer and each taking back has a line.
//!
//! [`started_by`]: crate::started_by

use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use launchers::adds::Pressed;
use manifest::bundle::permissions::at_use::{self, Ask, Kind, Said as Answered, State, Told};
use manifest::bundle::permissions::{self, Tier};

use super::runs::{self, Held};
use super::{Shared, account, menus, now, record, save_grants, write_whole};
use crate::bundles::grants::{Grant, Said};
use crate::bundles::protocol::Started;
use crate::bundles::registry::Place;
use crate::bundles::uses::{self, Uses};
use crate::started_by::{self, Is};
use crate::util;

/// The window server, which starts itself anew for each screen of a session
/// from the session's keeper.
const WINDOWD: &str = "/system/commands/windowd";

/// The most links of one account: its desktops' window servers.
const LINKS_OF_ONE_MAX: usize = 8;

/// The most links at all, each with a thread of its own.
const LINKS_MAX: usize = 64;

/// The most runs one link follows, as many as bundled itself does of one
/// person.
const FOLLOWS_MAX: usize = runs::WATCHERS_MAX;

/// How long a window server has to say whether the person pressed a button. It
/// says so at once.
const PRESS_WAIT: Duration = Duration::from_secs(3);

/// The most presses that one window server is asked about at once. A person
/// makes one at a time.
const PRESSES_MAX: usize = 4;

/// The window servers that follow their apps' permissions.
#[derive(Default)]
pub(super) struct Links(Mutex<Vec<Arc<Link>>>);

/// The link to one window server.
pub(super) struct Link {
    uid: u32,
    /// Held while a state is looked up and said, so that the last one said is
    /// how it stands. Taken before the runs' and the grants' locks, never
    /// while one of those is held.
    writer: Mutex<UnixStream>,
    /// The processes it wants to hear of.
    follows: Mutex<Vec<u64>>,
    /// The presses it was asked about and has not answered.
    presses: Mutex<Presses>,
    /// The apps of a later maker that it was told of last, held while they are
    /// looked up and said. Taken before the registry and before `writer`.
    makers: Mutex<Option<Vec<(String, u32)>>>,
}

/// The presses that a window server was asked about, each with who waits for
/// its answer.
#[derive(Default)]
struct Presses {
    /// The number given last.
    last: u64,
    waits: Vec<(u64, Sender<bool>)>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `permissions`: takes the connection `stream` of a process of `uid`'s as a
/// link, to be run once it no longer holds a request's place.
///
/// # Errors
///
/// When the process is not the window server of a screen session, and when
/// the account has too many links.
pub(super) fn open(shared: &Shared, uid: u32, stream: &UnixStream) -> Result<Arc<Link>, String> {
    let is = started_by::who(stream, uid, WINDOWD, &[WINDOWD])
        .map_err(|e| format!("who connects is not known: {}", util::strip_os_error(&e)))?;
    admitted(is)?;
    link(shared, uid, stream)
}

/// Whether the process that connects, which `is` the window server as the
/// system started it or not, may have a link.
fn admitted(is: Is) -> Result<(), String> {
    if is == Is::Theirs {
        return Ok(());
    }
    Err("only the window server of a screen session asks a person for permissions".into())
}

fn link(shared: &Shared, uid: u32, stream: &UnixStream) -> Result<Arc<Link>, String> {
    let writer = stream.try_clone().map_err(|e| format!("{e}"))?;
    let mut links = locked(&shared.links.0);
    let theirs = links.iter().filter(|link| link.uid == uid).count();
    if theirs >= LINKS_OF_ONE_MAX || links.len() >= LINKS_MAX {
        return Err("too many window servers follow permissions".into());
    }
    let writer = Mutex::new(writer);
    let (follows, presses, makers) = (Mutex::default(), Mutex::default(), Mutex::default());
    let link = Arc::new(Link { uid, writer, follows, presses, makers });
    links.push(Arc::clone(&link));
    Ok(link)
}

impl Links {
    /// Has the window server in which the person pressed `pressed`, in a window
    /// of the process `settings` of `uid`'s, tell the app of it or have it
    /// started. Only the one whose window that is says yes, and it says so once
    /// for each press.
    ///
    /// # Errors
    ///
    /// Why the app runs nothing, for the person.
    pub(super) fn press(&self, uid: u32, settings: u64, pressed: &Pressed) -> Result<(), String> {
        let Pressed { id, command, serial, .. } = pressed;
        self.ask(uid, |number| Told::Press {
            number,
            process: settings,
            serial: *serial,
            id: id.clone(),
            command: command.clone(),
        })
    }

    /// Whether the person did something in a window of the process `settings` of
    /// `uid`'s a moment ago, by the event with `serial`. It is spent with the
    /// answer.
    ///
    /// # Errors
    ///
    /// Why not, for the person.
    pub(super) fn person_did(&self, uid: u32, settings: u64, serial: u32) -> Result<(), String> {
        self.ask(uid, |number| Told::Did { number, process: settings, serial })
    }

    /// Asks each window server of `uid`'s what `told` makes of the number of the
    /// question, until one says yes.
    fn ask(&self, uid: u32, told: impl Fn(u64) -> Told) -> Result<(), String> {
        let links: Vec<Arc<Link>> =
            locked(&self.0).iter().filter(|link| link.uid == uid).cloned().collect();
        if links.is_empty() {
            return Err("no desktop says what you pressed".into());
        }
        let (says, said) = mpsc::channel();
        let asked: Vec<(&Arc<Link>, u64)> =
            links.iter().filter_map(|link| Some((link, link.ask(&told, &says)?))).collect();
        drop(says);
        let ran = any_yes(&said, PRESS_WAIT);
        for (link, number) in asked {
            locked(&link.presses).waits.retain(|(waits, _)| *waits != number);
        }
        if ran {
            Ok(())
        } else {
            Err("the desktop saw no press of yours for it: press it again".into())
        }
    }
}

/// Whether one of those that answer on `said` says yes within `wait`. It ends
/// as the last of them did, or is gone.
fn any_yes(said: &Receiver<bool>, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    loop {
        match said.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(true) => return true,
            Ok(false) => {}
            Err(_) => return false,
        }
    }
}

/// Where `kind` stands for the run `held` of `uid`'s.
pub(super) fn stands_for(shared: &Shared, uid: u32, held: &Held, kind: Kind) -> State {
    if !held.asks.contains(&kind) {
        return State::Undeclared;
    }
    if let Some((_, given)) = held.here.iter().find(|(of, _)| *of == kind) {
        return if *given { State::GrantedOnce } else { State::Denied };
    }
    let said = shared.grants().of(uid, &held.id, &held.key);
    match said.iter().find(|grant| grant.permission == kind.name()) {
        Some(grant) if grant.said == Said::Never => State::Denied,
        Some(_) if Answered::Allow.is_for(kind.holds(&held.id)) => State::Granted,
        _ => State::NotAsked,
    }
}

/// Tells each window server of `uid`'s where the permissions of its apps
/// stand, for `id` alone if it names one, and has Settings look again.
pub(super) fn changed(shared: &Shared, uid: u32, id: Option<&str>) {
    menus::permissions_changed(shared, uid);
    let links: Vec<Arc<Link>> =
        locked(&shared.links.0).iter().filter(|link| link.uid == uid).cloned().collect();
    for link in links {
        let follows = locked(&link.follows).clone();
        for process in follows {
            link.tell(shared, process, id);
        }
    }
}

/// Tells the window servers of whom a change in `place` reaches which of
/// their apps are of a later maker of their ID.
pub(super) fn makers_changed(shared: &Shared, place: Place) {
    let reaches = |link: &&Arc<Link>| place == Place::Everyone || place == Place::User(link.uid);
    let links: Vec<Arc<Link>> = locked(&shared.links.0).iter().filter(reaches).cloned().collect();
    for link in links {
        link.tell_makers(shared);
    }
}

/// Ends what holds for `permission` in each run of app `id` of `uid`'s, as
/// they took it away.
pub(super) fn end_here(shared: &Shared, uid: u32, id: &str, permission: &str) {
    if let Some(kind) = Kind::of(permission) {
        runs::forget_here(shared, uid, |of, held| of == id && held.0 == kind);
    }
}

/// The person `uid` gives the app `id` `permission` again. One that nobody
/// can give for good is not given: what they refused is forgotten, so that
/// the app may ask. Returns whether it is one of those.
///
/// # Errors
///
/// When that is not kept: the app may not ask then, as it could not after the
/// next start.
pub(super) fn may_ask_again(
    shared: &Shared,
    uid: u32,
    id: &str,
    permission: &str,
) -> Result<bool, String> {
    let Some(kind) = Kind::of(permission) else { return Ok(false) };
    if Answered::Allow.is_for(kind.holds(id)) {
        return Ok(false);
    }
    let mut grants = shared.grants();
    let before = grants.0.get(&uid).cloned();
    if let Some(records) = grants.0.get_mut(&uid) {
        records.retain(|record| record.id != id || record.grant.permission != permission);
    }
    if let Err(why) = save_grants(&grants, uid) {
        grants.0.extend(before.map(|before| (uid, before)));
        return Err(why);
    }
    drop(grants);
    runs::forget_here(shared, uid, |of, (other, given)| of == id && other == kind && !given);
    changed(shared, uid, Some(id));
    Ok(true)
}

/// Ends what each app of `uid`'s was given for this time alone.
fn end_once(shared: &Shared, uid: u32) {
    runs::forget_here(shared, uid, |_, (_, given)| given);
    changed(shared, uid, None);
}

impl Link {
    /// Runs the link: answers what the window server says on `stream` until
    /// it ends, or says what is none of its lines. `said` came with the line
    /// that opened the link.
    pub(super) fn run(self: &Arc<Link>, shared: &Shared, stream: UnixStream, said: Vec<u8>) {
        self.tell_makers(shared);
        let mut lines = BufReader::new(io::Cursor::new(said).chain(runs::Waits(stream)));
        loop {
            let mut line = Vec::new();
            let read = lines.by_ref().take(at_use::LINE_MAX as u64).read_until(b'\n', &mut line);
            if !read.is_ok_and(|read| read > 0) || line.pop() != Some(b'\n') {
                break;
            }
            let Some(ask) = str::from_utf8(&line).ok().and_then(Ask::read) else {
                eprintln!("bundled: user {}'s window server said no line of its own", self.uid);
                break;
            };
            self.hear(shared, ask);
        }
        locked(&shared.links.0).retain(|other| !Arc::ptr_eq(other, self));
        locked(&self.presses).waits.clear();
        let _ = locked(&self.writer).shutdown(std::net::Shutdown::Both);
        // Nobody would say that the session locks any more.
        end_once(shared, self.uid);
    }

    fn hear(&self, shared: &Shared, ask: Ask) {
        match ask {
            Ask::Follow { process } => {
                self.follow(shared, process);
                self.introduce(shared, process);
                self.tell(shared, process, None);
            }
            Ask::Answer { process, kind, said } => {
                answered(shared, self.uid, process, kind, said);
                self.tell(shared, process, None);
                menus::permissions_changed(shared, self.uid);
            }
            Ask::Used { process, kind } => {
                if let Some(held) = runs::held(shared, self.uid, process)
                    && stands_for(shared, self.uid, &held, kind).gives()
                {
                    used(shared, self.uid, &held.id, kind);
                }
            }
            Ask::Locked => end_once(shared, self.uid),
            Ask::Ran { number, ran } => {
                let waits = &mut locked(&self.presses).waits;
                if let Some(at) = waits.iter().position(|(waits, _)| *waits == number) {
                    // One that waits no more hears nothing.
                    let _ = waits.remove(at).1.send(ran);
                }
            }
        }
    }

    /// Asks the server what `told` makes of the question's number, which `says`
    /// is to have the answer of. Returns the number, or none if it cannot be
    /// asked.
    fn ask(&self, told: impl Fn(u64) -> Told, says: &Sender<bool>) -> Option<u64> {
        let number = {
            let mut presses = locked(&self.presses);
            if presses.waits.len() >= PRESSES_MAX {
                return None;
            }
            presses.last += 1;
            let number = presses.last;
            presses.waits.push((number, says.clone()));
            number
        };
        let writer = locked(&self.writer);
        if runs::send(&writer, told(number).line().as_bytes(), &[]).is_err() {
            // Part of a line may have gone, so nothing more can be said.
            let _ = writer.shutdown(std::net::Shutdown::Both);
            locked(&self.presses).waits.retain(|(waits, _)| *waits != number);
            return None;
        }
        Some(number)
    }

    /// Has the server hear of `process` from now on. Those that ended make
    /// room, and the server hears so of each. One that runs never does: what
    /// the person takes back from it later has to reach the server.
    fn follow(&self, shared: &Shared, process: u64) {
        let follows = locked(&self.follows).clone();
        if follows.contains(&process) {
            return;
        }
        if follows.len() >= FOLLOWS_MAX {
            for other in follows {
                if runs::held(shared, self.uid, other).is_none() {
                    self.tell(shared, other, None);
                }
            }
        }
        locked(&self.follows).push(process);
    }

    /// Says which apps are of a later maker of their ID, unless the server has
    /// heard just that. Two that come at once say it one after the other, each
    /// as it is then.
    fn tell_makers(&self, shared: &Shared) {
        let mut told = locked(&self.makers);
        let later: Vec<(String, u32)> = {
            let registry = shared.lock();
            let later = registry.later_makers(self.uid).into_iter();
            later.map(|(id, maker)| (id.to_owned(), maker)).collect()
        };
        if told.as_ref() == Some(&later) {
            return;
        }
        let apps = later.iter().map(|(id, maker)| Told::Maker { id: id.clone(), maker: *maker });
        let lines: String = apps.chain([Told::Makers]).map(|told| told.line()).collect();
        let writer = locked(&self.writer);
        if runs::send(&writer, lines.as_bytes(), &[]).is_err() {
            // Part of a line may have gone, so nothing more can be said.
            let _ = writer.shutdown(std::net::Shutdown::Both);
        }
        *told = Some(later);
    }

    /// Says which app `process` is, if it is one.
    fn introduce(&self, shared: &Shared, process: u64) {
        let writer = locked(&self.writer);
        if let Some(Held { id, name, .. }) = runs::held(shared, self.uid, process) {
            let _ = runs::send(&writer, Told::Run { process, id, name }.line().as_bytes(), &[]);
        }
    }

    /// Says where each kind stands for `process`, if it runs the app `id`
    /// or none is named.
    fn tell(&self, shared: &Shared, process: u64, id: Option<&str>) {
        let writer = locked(&self.writer);
        let lines = match runs::held(shared, self.uid, process) {
            Some(held) if id.is_some_and(|id| id != held.id) => return,
            Some(held) => Kind::ALL
                .map(|kind| {
                    let state = stands_for(shared, self.uid, &held, kind);
                    Told::State { process, kind, state }.line()
                })
                .concat(),
            None => {
                locked(&self.follows).retain(|other| *other != process);
                Told::NoRun { process }.line()
            }
        };
        if runs::send(&writer, lines.as_bytes(), &[]).is_err() {
            // Part of a line may have gone, so nothing more can be said.
            let _ = writer.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// The person `said` so to the question for `kind` that the process
/// `process` brought up.
fn answered(shared: &Shared, uid: u32, process: u64, kind: Kind, said: Answered) {
    let Some(held) = runs::held(shared, uid, process) else { return };
    let (id, name) = (&held.id, kind.name());
    let holds = kind.holds(id);
    if stands_for(shared, uid, &held, kind) != State::NotAsked || !said.is_for(holds) {
        return;
    }
    let user = account(uid).map_or_else(|_| format!("user {uid}"), |user| user.name);
    let kept = super::develop::is_kept(id, name);
    let how = match said {
        Answered::Allow => "allowed",
        Answered::Once => "allowed once",
        Answered::Never => "did not allow",
    };
    audit!("{user} {how} {id} {name}, on the desktop");
    if said == Answered::Once || !kept {
        runs::say_here(shared, uid, process, (kind, said != Answered::Never));
        return;
    }
    let said = if said == Answered::Allow { Said::Allow } else { Said::Never };
    let (given, asked) = (Vec::new(), Vec::new());
    let grant = Grant { permission: name.into(), said, since: now(), given, asked };
    if let Err(why) = record(shared, uid, id, held.key, grant) {
        eprintln!("bundled: what {user} said of {name} for {id} is lost at the next start: {why}");
    }
}

/// The app `id` of `uid`'s used `kind`, which it may.
pub(super) fn used(shared: &Shared, uid: u32, id: &str, kind: Kind) {
    shared.uses.change(uid, |uses| uses.used(id, kind, now()));
    menus::permissions_changed(shared, uid);
}

/// When each person last opened and used what, as [`uses`] keeps it.
#[derive(Default)]
pub(super) struct AllUses(Mutex<std::collections::BTreeMap<u32, Uses>>);

/// Whether a server gave the time since the computer started, as timed(8) says.
/// Until then the clock may be years off, and no date is old by it.
fn is_clock_set() -> bool {
    #[cfg(not(test))]
    let file = crate::timed::STATUS;
    #[cfg(test)]
    let file = format!("{}/timed", super::tests::state_folder());
    fs::read_to_string(file).is_ok_and(|text| crate::timed::is_synchronized(&text))
}

/// The file of `uid`'s.
fn uses_file(uid: u32) -> String {
    #[cfg(not(test))]
    let folder = uses::FOLDER;
    #[cfg(test)]
    let folder = super::tests::state_folder();
    format!("{folder}/{uid}.uses")
}

impl AllUses {
    /// What `look` finds in `uid`'s.
    fn with<T>(&self, uid: u32, look: impl FnOnce(&mut Uses) -> T) -> T {
        let mut all = locked(&self.0);
        look(
            all.entry(uid).or_insert_with(|| {
                Uses::read(&fs::read_to_string(uses_file(uid)).unwrap_or_default())
            }),
        )
    }

    /// Has `change` change `uid`'s, which are written if it says that there
    /// is news. What is not written is a date, which the next one mends.
    fn change(&self, uid: u32, change: impl FnOnce(&mut Uses) -> bool) {
        let written = self.with(uid, |uses| {
            if !change(uses) {
                return Ok(());
            }
            write_whole(&uses_file(uid), &uses.text(), 0o600)
        });
        if let Err(why) = written {
            eprintln!("bundled: when user {uid}'s apps were used is not kept: {why}");
        }
    }

    /// What is known of `uid`'s.
    pub(super) fn of(&self, uid: u32) -> Uses {
        self.with(uid, |uses| uses.clone())
    }

    /// Forgets the person `uid`.
    pub(super) fn forget_person(&self, uid: u32) {
        locked(&self.0).remove(&uid);
        // There may be none.
        let _ = fs::remove_file(uses_file(uid));
    }

    /// Forgets the app `id` of `uid`'s, whose data they removed with it.
    pub(super) fn forget(&self, uid: u32, id: &str) {
        self.change(uid, |uses| uses.forget(id));
    }
}

/// Makes the folder of the files, root's alone, as bundled starts.
///
/// # Errors
///
/// As the file system fails.
pub(super) fn make_folder() -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    let made = fs::DirBuilder::new().recursive(true).mode(0o700).create(uses::FOLDER);
    made.map_err(|e| format!("{}: {e}", uses::FOLDER))
}

/// The app `id` of `uid`'s starts, `how` so: one that nobody opened for
/// [`uses::IDLE`] loses first what it was allowed while it ran. A program
/// that runs the app is nobody who opens it.
pub(super) fn opened(shared: &Shared, uid: u32, id: &str, how: Started) {
    take_back_idle(shared, uid);
    if how == Started::Launched {
        shared.uses.change(uid, |uses| uses.opened(id, now(), is_clock_set()));
    }
}

/// Notes that each app which a person opened and has open still is in use, so
/// that one which is open for months keeps what it was allowed. bundled does
/// so each day.
pub(super) fn note_open(shared: &Shared) {
    for (uid, ids) in runs::opened(shared) {
        shared.uses.change(uid, |uses| {
            let is_set = is_clock_set();
            // Each of them, whatever is news.
            ids.iter().fold(false, |news, id| uses.opened(id, now(), is_set) | news)
        });
    }
}

/// The person `uid` wants what [`opened`] takes back from the apps that nobody
/// opens taken back, or with `on` off, does not.
pub(super) fn set_takes_back_idle(shared: &Shared, uid: u32, on: bool) {
    shared.uses.change(uid, |uses| uses.set_takes_back_idle(on));
    take_back_idle(shared, uid);
    menus::permissions_changed(shared, uid);
}

/// Takes back what each app of `uid`'s was allowed while it ran, if nobody
/// opened it for [`uses::IDLE`], unless the person does not want that. They are
/// asked again when the app wants it. While no server gave the time since the
/// computer started, nothing is taken back.
fn take_back_idle(shared: &Shared, uid: u32) {
    if !is_clock_set() {
        return;
    }
    note_open(shared);
    let now = now();
    let at_use = |name: &str| permissions::find(name).is_some_and(|p| p.tier == Tier::AtUse);
    let mut lost: Vec<String> = Vec::new();
    {
        let mut grants = shared.grants();
        let Some(records) = grants.0.get_mut(&uid) else { return };
        shared.uses.with(uid, |uses| {
            if !uses.takes_back_idle() {
                return;
            }
            records.retain(|record| {
                let grant = &record.grant;
                let goes = grant.said == Said::Allow
                    && at_use(&grant.permission)
                    && uses.is_idle(&record.id, grant.since, now);
                if goes {
                    lost.push(record.id.clone());
                }
                !goes
            });
        });
        if lost.is_empty() {
            return;
        }
        if let Err(why) = save_grants(&grants, uid) {
            eprintln!("bundled: what user {uid}'s idle apps lost is not written: {why}");
        }
    }
    lost.sort();
    lost.dedup();
    for id in &lost {
        audit!("{id} of user {uid} lost what it was allowed: nobody opened it for 90 days");
        changed(shared, uid, Some(id));
    }
}

#[cfg(test)]
mod tests;
