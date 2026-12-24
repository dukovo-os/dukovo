// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The hardware profiles an administrator drafts, sends and deletes (ADR
//! 0750), in `/system/state/reports/profiles`, root's alone:
//!
//! - `waiting/<id>.json`: one the person sent that the server did not take
//!   yet, by an ID made here. It is tried with the waits of a report
//!   ([`super::queue`]), for 30 days, and then dropped; one the server may
//!   have all the same is kept, as its key is what deletes it there. Each
//!   try after the first comes later still, by a random time of the
//!   entry's own, and never two in one look at the queue nor one with a
//!   report: whoever sees the connections cannot tell from their times
//!   that two profiles, or a profile and a report, are one machine's.
//! - `sent/<id>.json`: one the server took, by the server's ID, with the
//!   key that deletes it and the text that was sent, so that the person can
//!   read it again and delete it.
//! - `shared-before`: there once a profile was ever taken, and kept when
//!   all are deleted: what `first_share` says the opposite of. No profile
//!   says more than that of the ones before it.
//!
//! Each profile has an ID and a key of its own, both random. The log says
//! that a profile was sent and never which: a problem report takes lines of
//! the log along, and nothing may tie the two together.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

use super::keeper::{Answer, ENDED, Keeper};
use super::profile::{self, Found, Listed, Part, State};
use super::queue::{DAYS_TRIED, WAIT_MAX, read_all, wait_after};
use super::server::{self, Failure, Server, Taken, hex, is_profile_id};
use super::settings::Settings;
use super::store::write_whole;
use super::{log, unhex};
use crate::reports::profiles::{self, Changed, Choice, Drafted, Group, Offer, Shared, Waiting};

const SHARED_BEFORE: &str = "shared-before";
const DAY: u64 = 86_400;
/// The fewest digits of an ID that name a profile.
const ID_MIN: usize = 8;
/// The shortest and the longest time of its own a profile that waits is
/// held past the time of each try.
const HOLD_MIN: u64 = 5 * 60;
const HOLD_MAX: u64 = 3 * 60 * 60;
/// A try this long past its time was not looked at when it was due: the
/// machine was off, or its clock moved. All such would go out together.
const LATE: u64 = 10 * 60;
/// The longest such a one is held, which is short, so that a machine that
/// is never on for long sends it too.
const LATE_HOLD_MAX: u64 = 20 * 60;

/// The refusals.
const OFF: &str = "report.toml keeps this machine's hardware profile here (RPT-107)";
const NOT_TAKEN: &str = "This machine's reports server does not take hardware profiles (RPT-106)";
const NOT_READ: &str = "The profile is not the one you read: read it again, then send it (RPT-102)";
const NOT_ASKED: &str = "The server may have this profile, and to find out it has to be sent \
                         again, which report.toml does not let this machine do (RPT-107)";

/// Where profiles are sent and deleted: the servers, or a test's.
pub trait Reach {
    /// Sends `bytes` to `server` with the hash of their key.
    ///
    /// # Errors
    ///
    /// Why they did not get there, or what the server says.
    fn send(&self, server: &str, bytes: &[u8], key_hash: &str) -> Result<Taken, Failure>;

    /// Deletes the profile `id` from `server` with its key.
    ///
    /// # Errors
    ///
    /// As [`Reach::send`].
    fn delete(&self, server: &str, id: &str, key: &str) -> Result<(), Failure>;
}

impl Settings {
    /// A connection's settings to `server`, which was this machine's when a
    /// profile was sent and need not be now.
    fn reach(&self, server: &str) -> Server {
        Server::new(&Settings { server: server.into(), ..self.clone() })
    }
}

impl Reach for Settings {
    fn send(&self, server: &str, bytes: &[u8], key_hash: &str) -> Result<Taken, Failure> {
        self.reach(server).send_profile(bytes, key_hash)
    }

    fn delete(&self, server: &str, id: &str, key: &str) -> Result<(), Failure> {
        self.reach(server).delete_profile(id, key)
    }
}

/// A profile that waits to be sent, as its file holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    id: String,
    /// The server the person was told it goes to.
    server: String,
    since: u64,
    /// When it is tried next; 0 once it is tried no more.
    next: u64,
    tries: u32,
    /// The random time, chosen once, that it is held past each try's time.
    hold: u64,
    error: Option<String>,
    /// Whether a try may have got it there without an answer: deleting it
    /// then takes asking the server. It is on the disk before each try goes
    /// out, so that a try nobody saw the end of counts.
    may_be_there: bool,
    first_share: bool,
    key: String,
    text: String,
}

/// A profile the server took, as its file holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Sent {
    id: String,
    server: String,
    sent: u64,
    counted_from: String,
    key: String,
    text: String,
}

/// What of a profile sent earlier is compared with the machine now.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Earlier {
    system: EarlierSystem,
    devices: Vec<EarlierDevice>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct EarlierSystem {
    version: String,
}

#[derive(Debug, Deserialize)]
struct EarlierDevice {
    bus: String,
    id: String,
    state: State,
}

impl Answer for Drafted {
    const NOT_READ: &'static str = NOT_READ;

    fn name(&mut self, id: &str) {
        self.draft = id.to_string();
    }

    fn sha256(&self) -> &str {
        &self.sha256
    }

    fn text(&self) -> &str {
        &self.text
    }
}

/// The profiles of this machine.
pub struct Profiles {
    dir: PathBuf,
    drafts: Keeper<Found, Drafted>,
    /// Held while one is sent or deleted, so that none is sent twice at
    /// once or sent while it is deleted, and no two are the first.
    sending: Mutex<()>,
}

/// A profile an ID names.
enum Named {
    Waiting(Entry),
    Sent(Sent),
}

impl Profiles {
    /// Those in `dir`, the folder reportd keeps its things in.
    pub fn new(dir: &Path) -> Profiles {
        Profiles { dir: dir.join("profiles"), drafts: Keeper::default(), sending: Mutex::new(()) }
    }

    /// Makes the folders, root's alone.
    ///
    /// # Errors
    ///
    /// If one cannot be made.
    pub fn make(&self) -> io::Result<()> {
        for dir in [self.waiting_dir(), self.sent_dir()] {
            fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        }
        Ok(())
    }

    fn waiting_dir(&self) -> PathBuf {
        self.dir.join("waiting")
    }

    fn sent_dir(&self) -> PathBuf {
        self.dir.join("sent")
    }

    /// Every profile that waits, oldest first.
    fn waiting(&self) -> Vec<Entry> {
        let mut waiting: Vec<Entry> = read_all(&self.waiting_dir());
        waiting.sort_by(|a, b| a.since.cmp(&b.since).then(a.id.cmp(&b.id)));
        waiting
    }

    /// The profile `id` that waits, as it is on the disk now.
    fn waits(&self, id: &str) -> Option<Entry> {
        self.waiting().into_iter().find(|entry| entry.id == id)
    }

    /// Every profile sent, newest first.
    fn sent(&self) -> Vec<Sent> {
        let mut sent: Vec<Sent> = read_all(&self.sent_dir());
        sent.sort_by(|a, b| b.sent.cmp(&a.sent).then(a.id.cmp(&b.id)));
        sent
    }

    /// Whether a profile sent now is the machine's first: none was ever
    /// taken, and none that says it is the first waits.
    pub fn is_first(&self) -> bool {
        !self.dir.join(SHARED_BEFORE).exists()
            && self.sent().is_empty()
            && !self.waiting().iter().any(|entry| entry.first_share)
    }

    /// Drafts a profile of `found` for `user`, with every part in it.
    ///
    /// # Errors
    ///
    /// RPT-107, or when no random ID can be made.
    pub fn draft(
        &self,
        user: u32,
        found: Found,
        settings: &Settings,
        now: u64,
    ) -> Result<Drafted, String> {
        allowed(settings)?;
        let answer = answer(&found, &Choice::default(), settings.host())?;
        self.drafts.add(user, found, answer, now)
    }

    /// Makes `user`'s draft, whose ID and hash `named` has, of what
    /// `choice` leaves in it.
    ///
    /// # Errors
    ///
    /// RPT-107, RPT-101, RPT-102, and a choice of what is not there.
    pub fn change(
        &self,
        user: u32,
        named: (&str, &str),
        choice: &Choice,
        settings: &Settings,
        now: u64,
    ) -> Result<Drafted, String> {
        allowed(settings)?;
        self.drafts.change(user, named, now, |found| answer(found, choice, settings.host()))
    }

    /// Queues `user`'s draft, whose ID and hash `named` has, and tries it
    /// at once: the draft ends once it is queued.
    ///
    /// # Errors
    ///
    /// RPT-107, RPT-101, RPT-102, RPT-106 from a server that takes no
    /// profiles, and a file that cannot be written. The draft is kept then.
    pub fn send(
        &self,
        user: u32,
        named: (&str, &str),
        settings: &Settings,
        reach: &dyn Reach,
        now: u64,
    ) -> Result<Shared, String> {
        allowed(settings)?;
        let _sending = self.sending.lock().unwrap_or_else(PoisonError::into_inner);
        let taken = self.drafts.take(user, named.0, named.1, now)?;
        // One sent since it was drafted made its `first_share` untrue: this
        // draft ends, and the next one says it right.
        if taken.base().first_share && !self.is_first() {
            return Err(ENDED.into());
        }
        let queued = self.queue(taken.text(), taken.base().first_share, settings, now);
        let id = match queued {
            Ok(id) => id,
            Err(why) => {
                self.drafts.put_back(taken);
                return Err(why);
            }
        };
        log(6, "a hardware profile is queued");
        match self.try_held(&id, reach, now) {
            Ok(sent) => {
                Ok(Shared { id: sent.id, counted_from: Some(sent.counted_from), waiting: None })
            }
            Err(Failure::Refused(404, _)) => {
                self.forget_waiting(&id);
                self.drafts.put_back(taken);
                Err(NOT_TAKEN.into())
            }
            Err(failure) => {
                Ok(Shared { id, counted_from: None, waiting: Some(failure.to_string()) })
            }
        }
    }

    /// Writes `text` to the queue, with a new ID, which it gives, and key.
    fn queue(
        &self,
        text: &str,
        first_share: bool,
        settings: &Settings,
        now: u64,
    ) -> Result<String, String> {
        let random = SystemRandom::new();
        let (mut id, mut key, mut hold) = ([0u8; 16], [0u8; 32], [0u8; 8]);
        random
            .fill(&mut id)
            .and_then(|()| random.fill(&mut key))
            .and_then(|()| random.fill(&mut hold))
            .map_err(|_| "the system has no random numbers to make the profile's key with")?;
        let entry = Entry {
            id: hex(&id),
            server: settings.server.clone(),
            since: now,
            next: now,
            tries: 0,
            hold: HOLD_MIN + u64::from_ne_bytes(hold) % (HOLD_MAX - HOLD_MIN),
            error: None,
            may_be_there: false,
            first_share,
            key: hex(&key),
            text: text.into(),
        };
        self.put(&entry).map_err(|err| {
            format!("cannot queue the profile: {}", crate::util::strip_os_error(&err))
        })?;
        Ok(entry.id)
    }

    fn put(&self, entry: &Entry) -> io::Result<()> {
        write_json(&self.waiting_dir(), &entry.id, entry)
    }

    fn forget_waiting(&self, id: &str) {
        let _ = fs::remove_file(self.waiting_dir().join(format!("{id}.json")));
    }

    /// Tries to send the profile `id` that waits, and keeps what became of
    /// it. `sending` is held.
    fn try_held(&self, id: &str, reach: &dyn Reach, now: u64) -> Result<Sent, Failure> {
        // As it is now: another try may have changed it, sent it, or a
        // person deleted it, while this one waited for the lock.
        let Some(mut entry) = self.waits(id) else {
            return Err(Failure::Unreachable("it is sent or deleted already".into()));
        };
        let was_there = entry.may_be_there;
        entry.may_be_there = true;
        entry.tries = entry.tries.saturating_add(1);
        entry.next = now + wait_after(entry.tries) + entry.hold;
        self.put(&entry).map_err(|err| {
            let why = crate::util::strip_os_error(&err);
            Failure::Unreachable(format!("this machine cannot note that it is sent: {why}"))
        })?;
        let key = unhex(&entry.key).unwrap_or_default();
        match reach.send(&entry.server, entry.text.as_bytes(), &server::key_hash(&key)) {
            Ok(taken) => {
                let sent = Sent {
                    id: taken.id,
                    server: entry.server,
                    sent: now,
                    counted_from: taken.counted_from,
                    key: entry.key,
                    text: entry.text,
                };
                // The mark first: a profile that says it is the first when
                // it is not would count a machine twice.
                let kept = write_whole(&self.dir, SHARED_BEFORE, b"")
                    .and_then(|()| write_json(&self.sent_dir(), &sent.id, &sent));
                match kept {
                    Ok(()) => self.forget_waiting(&entry.id),
                    // It stays in the queue: sent again with its key, it
                    // is the same profile to the server.
                    Err(err) => log(3, &format!("a hardware profile was sent and not kept: {err}")),
                }
                log(6, "a hardware profile was sent");
                Ok(sent)
            }
            Err(failure) => {
                entry.may_be_there = was_there || failure.may_be_done();
                if let Failure::Refused(status, _) = &failure
                    && !failure.passing()
                {
                    // Not in the server's words, which could hold anything:
                    // a problem report takes this line along.
                    log(4, &format!("the reports server refused a hardware profile: {status}"));
                }
                entry.error = Some(failure.to_string());
                if let Err(err) = self.put(&entry) {
                    log(3, &format!("cannot note a hardware profile's try: {err}"));
                }
                Err(failure)
            }
        }
    }

    /// Tries the profile that is due, unless report.toml no longer lets
    /// any be sent, and gives those up that were tried for 30 days. One is
    /// tried at most, and none when a report was tried (`report_tried`);
    /// another that is due then waits for its own time.
    pub fn send_due(&self, settings: &Settings, reach: &dyn Reach, now: u64, report_tried: bool) {
        let mut busy = report_tried;
        for Entry { id, .. } in self.waiting() {
            let _sending = self.sending.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(entry) = self.waits(&id).filter(|entry| entry.next != 0) else {
                continue;
            };
            // A try further off than any wait was set by a clock that was
            // wrong.
            let astray =
                entry.next > now + WAIT_MAX + entry.hold || now.saturating_sub(entry.next) > LATE;
            let due = entry.next <= now;
            if now.saturating_sub(entry.since) > DAYS_TRIED * DAY {
                self.give_up(entry);
            } else if settings.profiles && astray {
                let hold = HOLD_MIN + entry.hold % (LATE_HOLD_MAX - HOLD_MIN);
                self.hold_back(entry, now + hold);
            } else if settings.profiles && busy && due {
                let until = now + entry.hold;
                self.hold_back(entry, until);
            } else if settings.profiles && due {
                let _ = self.try_held(&id, reach, now);
                busy = true;
            }
        }
    }

    /// Puts `entry`'s next try off until `next`. `sending` is held.
    fn hold_back(&self, mut entry: Entry, next: u64) {
        entry.next = next;
        if let Err(err) = self.put(&entry) {
            log(3, &format!("cannot put a hardware profile's next try off: {err}"));
        }
    }

    /// Tries `entry` no more. One that the server may have stays here with
    /// its key until the person deletes it. `sending` is held.
    fn give_up(&self, mut entry: Entry) {
        log(4, "a hardware profile was not sent in 30 days and is tried no more");
        if !entry.may_be_there {
            self.forget_waiting(&entry.id);
            return;
        }
        entry.next = 0;
        if let Err(err) = self.put(&entry) {
            log(3, &format!("cannot note that a hardware profile is tried no more: {err}"));
        }
    }

    /// The profile whose ID is `id`, or starts with it.
    fn named(&self, id: &str) -> Result<Named, String> {
        let digits = id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !digits || !(ID_MIN..=32).contains(&id.len()) {
            return Err(format!("a profile's ID is at least {ID_MIN} hex digits of it"));
        }
        let waiting =
            self.waiting().into_iter().map(|entry| (entry.id.clone(), Named::Waiting(entry)));
        let sent = self.sent().into_iter().map(|sent| (sent.id.clone(), Named::Sent(sent)));
        let mut named = waiting.chain(sent).filter(|(whole, _)| whole.starts_with(id));
        match (named.next(), named.next()) {
            (Some((_, one)), None) => Ok(one),
            (None, _) => Err(format!("no hardware profile {id} was sent from here")),
            (Some(_), Some(_)) => Err(format!("more than one hardware profile starts with {id}")),
        }
    }

    /// The exact text of the profile `id`.
    ///
    /// # Errors
    ///
    /// An ID that names none, or more than one.
    pub fn text(&self, id: &str) -> Result<String, String> {
        Ok(match self.named(id)? {
            Named::Waiting(entry) => entry.text,
            Named::Sent(sent) => sent.text,
        })
    }

    /// Deletes the profile `id`: from the server, once it is there, and
    /// then here.
    ///
    /// # Errors
    ///
    /// An ID that names none, or more than one, and a server that does not
    /// say that it deleted it: the profile is kept here then, as its key is
    /// what deletes it. RPT-107 for one that would have to be sent again.
    pub fn delete(
        &self,
        id: &str,
        settings: &Settings,
        reach: &dyn Reach,
        now: u64,
    ) -> Result<(), String> {
        let _sending = self.sending.lock().unwrap_or_else(PoisonError::into_inner);
        let (sent, waited) = match self.named(id)? {
            Named::Sent(sent) => (sent, None),
            Named::Waiting(entry) if !entry.may_be_there => {
                self.forget_waiting(&entry.id);
                log(6, "a hardware profile was taken out of the queue");
                return Ok(());
            }
            // The server may have it, under an ID it could not tell: sent
            // again with the same key, it answers with that ID.
            Named::Waiting(_) if !settings.profiles => return Err(NOT_ASKED.into()),
            Named::Waiting(entry) => {
                match self.try_held(&entry.id, reach, now) {
                    Ok(sent) => (sent, Some(entry.id)),
                    // It looks for the key before it reads the text: what
                    // it refuses as a text it has no profile of.
                    Err(Failure::Refused(422, _)) => {
                        self.forget_waiting(&entry.id);
                        return Ok(());
                    }
                    Err(failure) => {
                        return Err(format!(
                            "The server may have it, and does not say so now ({failure}): \
                             delete it again later"
                        ));
                    }
                }
            }
        };
        reach.delete(&sent.server, &sent.id, &sent.key).map_err(|failure| failure.to_string())?;
        let _ = fs::remove_file(self.sent_dir().join(format!("{}.json", sent.id)));
        // It waits still where the disk had no room for it among those sent.
        if let Some(waited) = waited {
            self.forget_waiting(&waited);
        }
        log(6, "a hardware profile was deleted from the server");
        Ok(())
    }

    /// What was shared from here, and whether there is a reason to ask for
    /// a profile now: `version` is the release that runs, and `devices`
    /// reads the machine's devices, if they are to be compared.
    pub fn list(
        &self,
        settings: &Settings,
        version: &str,
        devices: impl FnOnce() -> Vec<Listed>,
    ) -> profiles::Profiles {
        let (sent, waiting) = (self.sent(), self.waiting());
        let earlier = |text: &str| serde_json::from_str::<Earlier>(text).unwrap_or_default();
        // One that is tried no more waits for nothing, and may be at the
        // server: with none sent, it is what was shared last.
        let given_up = waiting.iter().rev().find(|entry| entry.next == 0);
        let last = sent.first().map(|sent| &sent.text).or(given_up.map(|entry| &entry.text));
        let offer = if !settings.profiles || waiting.iter().any(|entry| entry.next != 0) {
            None
        } else if let Some(last) = last {
            let last = earlier(last);
            (last.system.version != version)
                .then(|| changes(&last, &devices()))
                .filter(|changes| !changes.is_empty())
                .map(|changes| Offer::Changed { changes })
        } else {
            self.is_first().then_some(Offer::First)
        };
        profiles::Profiles {
            enabled: settings.profiles,
            server: settings.host().into(),
            version: version.into(),
            offer,
            sent: sent
                .into_iter()
                .map(|sent| profiles::Sent {
                    devices: u32::try_from(earlier(&sent.text).devices.len()).unwrap_or(u32::MAX),
                    id: sent.id,
                    sent: sent.sent,
                    counted_from: sent.counted_from,
                })
                .collect(),
            waiting: waiting
                .into_iter()
                .map(|entry| Waiting {
                    id: entry.id,
                    since: entry.since,
                    tries: entry.tries,
                    error: entry.error,
                    next: entry.next,
                })
                .collect(),
        }
    }
}

/// Refuses, with RPT-107, where report.toml says that no profile goes out.
fn allowed(settings: &Settings) -> Result<(), String> {
    if settings.profiles { Ok(()) } else { Err(OFF.into()) }
}

/// Writes `item` to `<id>.json` in `dir`.
fn write_json(dir: &Path, id: &str, item: &impl Serialize) -> io::Result<()> {
    // An ID of the server's names a file here.
    if !is_profile_id(id) {
        return Err(io::Error::other("the profile's ID is not one"));
    }
    let text = serde_json::to_string_pretty(item).map_err(io::Error::other)?;
    write_whole(dir, &format!("{id}.json"), text.as_bytes())
}

/// The profile `choice` makes of `found`, for `server`: its text, its hash,
/// and every part with whether it is in.
fn answer(found: &Found, choice: &Choice, server: &str) -> Result<Drafted, String> {
    let text = found.profile(choice)?.text();
    if text.len() > profile::PROFILE_MAX {
        return Err(format!(
            "The profile is larger than {} KiB: leave some of it out",
            profile::PROFILE_MAX / 1024
        ));
    }
    let hash = ring::digest::digest(&ring::digest::SHA256, text.as_bytes());
    let parts = (1u32..).zip(&found.parts).map(|(number, listed)| {
        let (group, device) = match &listed.part {
            Part::Device(device) if device.may_be_plugged_in() => (Group::PluggedIn, Some(device)),
            Part::Device(device) => (Group::Device, Some(device)),
            Part::Disk(_) => (Group::Disk, None),
            Part::Monitor(_) => (Group::Monitor, None),
        };
        let included = !choice.leave_out.contains(&number);
        profiles::Part {
            number,
            group,
            name: listed.name.clone(),
            class: listed.class.clone(),
            count: listed.count,
            id: device.map(|device| device.id().to_string()),
            driver: device.and_then(|device| device.driver()).map(str::to_string),
            state: device.map(|device| device.state().as_str().to_string()),
            error: listed.error.clone(),
            included,
            problems: included && choice.problems.contains(&number),
        }
    });
    Ok(Drafted {
        draft: String::new(),
        sha256: hex(hash.as_ref()),
        server: server.into(),
        parts: parts.collect(),
        text,
        matched: found.matched.iter().map(|what| (*what).to_string()).collect(),
        health: found.health,
        past_limits: found.past_limits,
    })
}

/// The devices of `earlier` whose state is another in `now`: the worst
/// state each time, where a machine has several of a device. Nothing is
/// said of a device that is new, gone, or was left out, nor of one whose
/// state the system cannot tell.
fn changes(earlier: &Earlier, now: &[Listed]) -> Vec<Changed> {
    let mut before: BTreeMap<(&str, &str), State> = BTreeMap::new();
    for device in &earlier.devices {
        let state = before.entry((&device.bus, &device.id)).or_insert(device.state);
        *state = device.state.max(*state);
    }
    let mut after: BTreeMap<(&str, &str), (State, &str)> = BTreeMap::new();
    for listed in now {
        let Part::Device(device) = &listed.part else { continue };
        let entry = after
            .entry((device.bus(), device.id()))
            .or_insert((device.state(), listed.name.as_str()));
        entry.0 = entry.0.max(device.state());
    }
    after
        .into_iter()
        .filter_map(|(device, (to, name))| {
            let from = *before.get(&device)?;
            (from != to && from != State::NotTold && to != State::NotTold).then(|| Changed {
                name: name.into(),
                from: from.as_str().into(),
                to: to.as_str().into(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
