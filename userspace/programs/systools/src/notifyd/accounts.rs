// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What happens to a notification, for every account it is for (ADR 1205):
//! it comes, shows as each account's settings say, is answered, replaced or
//! taken back, and goes.
//!
//! Each account has a [`Store`]. The system's own notifications, which are
//! for everyone, are kept once, in root's, and join each account's list as
//! it is read; what an account did with one of them is a mark in its own
//! store. One that root addresses to some accounts is kept in each of
//! theirs. All have their numbers from one count.
//!
//! Nothing here knows a socket: each call takes the time and returns the
//! [`Event`]s that connections are to be told of.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use notifications::{
    Answer, Change, Group, Notification, REPLY_MAX, ROOT, Send, Settings, Told, Urgency, clean,
};

use super::Clock;
use super::senders::{Owner, Sender};
use super::store::{self, Kept, Showing, Store};
use super::times::{self, Due, Timed};

/// The longest wait for something that is due by the clock, which may be
/// set meanwhile.
const CLOCK_WAIT: Duration = Duration::from_secs(60);

/// What connections are to be told of.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The desktops of an account are told this.
    Desktops(u32, Told),
    /// Desktops, and those who follow, are told of a notification.
    Came(Box<Came>),
    /// A person answered one.
    Answered(Ear, Answer),
    /// One is gone that nobody answered.
    Closed {
        /// Who hears of it.
        ear: Ear,
        /// Its number.
        id: u64,
        /// Its sender's key for it.
        key: Option<String>,
    },
}

/// Who hears what became of a notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ear {
    /// Whose it is.
    pub owner: Owner,
    /// The process that sent it.
    pub process: u64,
}

/// A notification that came, or whose progress did.
#[derive(Clone, Debug, PartialEq)]
pub struct Came {
    note: Notification,
    /// It is where it was, and only its progress is another.
    only_progress: bool,
    /// How it shows to each account that is told of it.
    shown: BTreeMap<u32, Showing>,
}

/// Who reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reader {
    /// A desktop, for its account.
    Desktop(u32),
    /// A program of the account's.
    Program(u32),
}

impl Reader {
    /// The account it reads for.
    pub fn account(self) -> u32 {
        match self {
            Reader::Desktop(account) | Reader::Program(account) => account,
        }
    }

    /// Whether it is one of root's programs, which read every account's.
    fn reads_all(self) -> bool {
        self == Reader::Program(ROOT)
    }
}

/// A desktop: whose, and the number of its session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desktop {
    /// The account it shows the notifications of.
    pub account: u32,
    /// The session it is of.
    pub session: u64,
}

/// Where a kept notification is: the account in whose store, and its number.
pub type Place = (u32, u64);

/// Whether `note` is the system's, for everyone.
fn is_everyones(note: &Notification) -> bool {
    note.user == Some(ROOT) && note.to.is_empty()
}

/// The accounts in whose stores `note` is kept.
fn homes(note: &Notification) -> Vec<u32> {
    if note.to.is_empty() { vec![note.user.unwrap_or(ROOT)] } else { note.to.clone() }
}

/// Whether `new` says what `old` said but for its progress.
fn differs_in_progress(old: &Notification, new: &Notification) -> bool {
    let said = |note: &Notification| Notification {
        id: 0,
        time: String::new(),
        process: 0,
        progress: None,
        asks: false,
        seen: false,
        ..note.clone()
    };
    let has_progress = old.progress.is_some() || new.progress.is_some();
    has_progress && new.picture.is_none() && said(old) == said(new)
}

impl Came {
    /// It as `reader` is told of it, if they are.
    pub fn told_to(&self, reader: Reader) -> Option<Notification> {
        let mut note = self.note.clone();
        if reader.reads_all() {
            // What the consoles show of an account's is what the account
            // lets show, and the system's shows there whatever it is.
            let banner = is_everyones(&note) || self.shown.values().any(|shown| shown.banner);
            note.banner = banner && !self.only_progress;
            return Some(note);
        }
        let shown = self.shown.get(&reader.account())?;
        if !shown.kept && matches!(reader, Reader::Desktop(_)) {
            return None;
        }
        (note.banner, note.crowded, note.asks) = (shown.banner, shown.crowded, shown.asks);
        Some(note.told_to(reader.account()))
    }
}

/// Every account's notifications.
pub struct Accounts {
    /// The folder of the accounts' folders.
    folder: PathBuf,
    /// The folder of the pictures that are not to be on the disk.
    live: PathBuf,
    /// The stores in use, and root's always.
    stores: BTreeMap<u32, Store>,
    /// The number of the next notification to come.
    next: u64,
    /// The computer's time zone.
    zone: TimeZone,
}

impl Accounts {
    /// Those kept in `folder`. What an earlier notifyd left in `live`, the
    /// folders of guests, whose sessions are over, and those of accounts
    /// that are no more by `exists`, which went while no notifyd ran, are
    /// removed.
    ///
    /// # Errors
    ///
    /// When `folder` cannot be made root's alone.
    pub fn open(
        folder: &Path,
        live: &Path,
        exists: impl Fn(u32) -> bool,
        clock: Clock,
        zone: TimeZone,
    ) -> io::Result<Accounts> {
        store::make_private(folder)?;
        store::remove_folder(live);
        let mut accounts = Accounts {
            folder: folder.into(),
            live: live.into(),
            stores: BTreeMap::new(),
            next: 1,
            zone,
        };
        for account in accounts.on_the_disk() {
            if accounts::guest::BLOCK.contains(&account) || !exists(account) {
                store::remove_folder(&accounts.folder.join(account.to_string()));
                continue;
            }
            let highest = accounts.load(account, clock).highest();
            accounts.next = accounts.next.max(highest + 1);
            accounts.let_go(|_| false);
        }
        accounts.load(ROOT, clock);
        Ok(accounts)
    }

    /// The accounts with a folder.
    fn on_the_disk(&self) -> Vec<u32> {
        let folders = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        folders.filter_map(|entry| entry.file_name().to_str()?.parse().ok()).collect()
    }

    /// The store of `account`, read when it is not in use yet.
    pub fn load(&mut self, account: u32, clock: Clock) -> &mut Store {
        self.stores.entry(account).or_insert_with(|| {
            let name = account.to_string();
            Store::read(self.folder.join(&name), self.live.join(name), clock, &self.zone)
        })
    }

    /// Reads the store of every account that has one.
    fn load_all(&mut self, clock: Clock) {
        for account in self.on_the_disk() {
            self.load(account, clock);
        }
    }

    /// Lets go of the stores that nobody uses, by `used`, and that are on
    /// the disk as they are.
    pub fn let_go(&mut self, used: impl Fn(u32) -> bool) {
        self.stores.retain(|&account, store| {
            account == ROOT || used(account) || store.desktops > 0 || !store.is_on_the_disk()
        });
    }

    /// Takes the computer's time zone, which may be another than before.
    pub fn set_zone(&mut self, zone: TimeZone) {
        if zone != self.zone {
            self.zone = zone;
            self.stores.values_mut().for_each(|store| store.plan(&self.zone));
        }
    }

    /// The number of what comes next.
    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }

    /// Takes what `sender` sends, with its picture's bytes: its number, and
    /// what comes of it.
    ///
    /// # Errors
    ///
    /// Why it is refused, for the sender's programmer.
    pub fn send(
        &mut self,
        sender: &Sender,
        send: &Send,
        picture: Option<&[u8]>,
        clock: Clock,
    ) -> Result<(u64, Vec<Event>), String> {
        let mut note = sender.notification(send, clock.rfc3339())?;
        let (owner, group, homes) = (sender.owner(), note.group(), homes(&note));
        for &home in &homes {
            let store = self.load(home, clock);
            if let Some(app) = &sender.app {
                store.may_be_critical(&group, app.may_be_critical, clock);
            }
        }
        let (key, replaces) = (send.key.as_deref(), send.replaces);
        let Some(at) = &send.at else {
            let mut stores = homes.iter().map(|home| &self.stores[home]);
            let place = stores.find_map(|store| store.place(&owner, key, replaces));
            note.id = place.unwrap_or(self.next);
            let id = note.id;
            return Ok((id, self.arrive(&homes, note, &owner, picture, clock)));
        };
        let repeat = send.repeat.as_ref().map(times::of_each_day_once);
        let done = times::begin(at, repeat.as_ref(), clock.seconds(), &self.zone)?;
        let mut stores = homes.iter().map(|home| &self.stores[home]);
        let place = stores.find_map(|store| store.timed_place(&owner, key, replaces));
        note.id = place.unwrap_or_else(|| self.number());
        let id = note.id;
        let timed = Timed { note, owner, at: at.clone(), repeat, done };
        for home in &homes {
            if let Some(store) = self.stores.get_mut(home) {
                store.wait_for_time(timed.clone(), picture, clock, &self.zone)?;
            }
        }
        Ok((id, Vec::new()))
    }

    /// Has `note` of `owner`'s, which has its number, come to the accounts
    /// `homes`, or to everyone.
    fn arrive(
        &mut self,
        homes: &[u32],
        mut note: Notification,
        owner: &Owner,
        picture: Option<&[u8]>,
        clock: Clock,
    ) -> Vec<Event> {
        let (id, group, first) = (note.id, note.group(), &self.stores[&homes[0]]);
        if note.urgency == Urgency::Critical {
            if matches!(group, Group::App(_)) && !first.lets_be_critical(&group) {
                note.urgency = Urgency::Normal;
            } else {
                // It stays until it is answered.
                (note.seconds, note.timed) = (0, false);
            }
        }
        // One of the accounts it is for may be done with it.
        let mut stores = homes.iter().map(|home| &self.stores[home]);
        let before = stores.find_map(|store| store.find(id));
        let before = before.filter(|before| before.owner == *owner);
        if before.is_some_and(|before| differs_in_progress(&before.note, &note)) {
            return self.progress(homes, &note, clock);
        }
        let turn = self.number();
        let everyones = is_everyones(&note);
        let audience: Vec<u32> =
            if everyones { self.stores.keys().copied().collect() } else { homes.to_vec() };
        let mut shown = BTreeMap::new();
        for account in audience {
            let Some(store) = self.stores.get_mut(&account) else { continue };
            if let Some(showing) = store.shows(&note, owner, clock, &self.zone) {
                shown.insert(account, showing);
            }
        }
        let mut gone = Vec::new();
        for home in homes {
            let Some(store) = self.stores.get_mut(home) else { continue };
            let showing = shown.get(home);
            if everyones || showing.is_some_and(|showing| showing.kept) {
                let asks = !everyones && showing.is_some_and(|showing| showing.asks);
                let note = Notification { asks, ..note.clone() };
                let kept = Kept::new(note, owner.clone(), turn, clock.seconds());
                gone.extend(store.keep(kept, picture, clock).into_iter().map(|kept| (*home, kept)));
            } else {
                let replaced = store.make_way(owner, &note, clock);
                gone.extend(replaced.into_iter().map(|kept| (*home, kept)));
                store.drop_picture_unless_used(id);
            }
        }
        let mut events = self.gone(gone);
        events.push(Event::Came(Box::new(Came { note, only_progress: false, shown })));
        events
    }

    /// Has the kept notification of `note`'s number show the progress `note`
    /// has. It stays where it is, seen or not, and shows no banner again: a
    /// bar that moves is no news.
    fn progress(&mut self, homes: &[u32], note: &Notification, clock: Clock) -> Vec<Event> {
        for home in homes {
            if let Some(store) = self.stores.get_mut(home) {
                store.set_progress(note, clock);
            }
        }
        let mut stores = homes.iter().map(|home| &self.stores[home]);
        let Some(kept) = stores.find_map(|store| store.find(note.id)) else { return Vec::new() };
        let shown = self.stores.iter().filter(|(_, store)| {
            if is_everyones(&kept.note) {
                !store.cleared.contains(&kept.turn) && !store.hides(note)
            } else {
                store.find(note.id).is_some()
            }
        });
        let as_before = Showing { asks: kept.note.asks, kept: true, ..Showing::default() };
        let shown = shown.map(|(account, _)| (*account, as_before)).collect();
        let came = Came { note: kept.note.clone(), only_progress: true, shown };
        vec![Event::Came(Box::new(came))]
    }

    /// What is told of `gone`, each with the account whose store had it.
    fn gone(&self, gone: Vec<(u32, Kept)>) -> Vec<Event> {
        let mut told: BTreeMap<u32, Vec<u64>> = BTreeMap::new();
        let mut closed = BTreeMap::new();
        for (home, kept) in gone {
            let id = kept.note.id;
            if is_everyones(&kept.note) {
                let had = |store: &Store| !store.cleared.contains(&kept.turn);
                let had = self.stores.iter().filter(|(_, store)| had(store));
                had.for_each(|(account, _)| told.entry(*account).or_default().push(id));
            } else {
                told.entry(home).or_default().push(id);
            }
            closed.insert(id, kept);
        }
        let told = told.into_iter().map(|(account, ids)| Event::Desktops(account, Told::Gone(ids)));
        let closed = closed.into_values().map(|kept| Event::Closed {
            id: kept.note.id,
            key: kept.note.key,
            ear: Ear { owner: kept.owner, process: kept.note.process },
        });
        told.chain(closed).collect()
    }

    /// Takes back what `sender` sent with the key `key`.
    pub fn withdraw(&mut self, sender: &Sender, key: &str, clock: Clock) -> Vec<Event> {
        let owner = sender.owner();
        self.load(owner.user.unwrap_or(ROOT), clock);
        if owner.is_the_system() {
            // It may have been addressed to any account.
            self.load_all(clock);
        }
        let mut gone = Vec::new();
        for (&account, store) in &mut self.stores {
            if !owner.is_the_system() && owner.user.unwrap_or(ROOT) != account {
                continue;
            }
            let theirs = store.take_back(&owner, key, clock, &self.zone);
            gone.extend(theirs.into_iter().map(|kept| (account, kept)));
        }
        self.gone(gone)
    }

    /// What `account` has: its own and what is addressed to it, and the
    /// system's that it is not done with. In no order.
    fn of(&self, account: u32) -> impl Iterator<Item = (u32, &Kept)> {
        let store = self.stores.get(&account);
        let own = store.into_iter().flat_map(Store::kept).filter(|k| !is_everyones(&k.note));
        let everyones = self.stores.get(&ROOT).into_iter().flat_map(Store::kept).filter(move |k| {
            let has = |store: &Store| !store.cleared.contains(&k.turn) && !store.hides(&k.note);
            is_everyones(&k.note) && store.is_some_and(has)
        });
        own.map(move |kept| (account, kept)).chain(everyones.map(|kept| (ROOT, kept)))
    }

    /// Number `id` of what `account` has.
    fn find(&self, account: u32, id: u64) -> Result<(u32, &Kept), String> {
        let found = self.of(account).find(|(_, kept)| kept.note.id == id);
        found.ok_or_else(|| format!("there is no notification {id} any more"))
    }

    /// Where the newest `count` that `reader` has are, or all, oldest first.
    pub fn list(&mut self, reader: Reader, count: Option<usize>, clock: Clock) -> Vec<Place> {
        let mut places: BTreeMap<u64, Place> = BTreeMap::new();
        if reader.reads_all() {
            if count != Some(0) {
                self.load_all(clock);
            }
            // One that several accounts have is listed once.
            let mut listed = BTreeSet::new();
            for (&account, store) in &self.stores {
                let kept = store.kept().iter().filter(|kept| listed.insert(kept.note.id));
                places.extend(kept.map(|kept| (kept.turn, (account, kept.note.id))));
            }
        } else {
            self.load(reader.account(), clock);
            let theirs = self.of(reader.account());
            places.extend(theirs.map(|(home, kept)| (kept.turn, (home, kept.note.id))));
        }
        let skipped = count.map_or(0, |count| places.len().saturating_sub(count));
        places.into_values().skip(skipped).collect()
    }

    /// The kept notification at `place` as `reader` is told of it, if it is
    /// there still. It is no news, so it shows a banner only if it waits for
    /// an answer and was not seen.
    pub fn read(&self, reader: Reader, (home, id): Place) -> Option<Notification> {
        let kept = self.stores.get(&home)?.find(id)?;
        let mut note = kept.note.clone();
        if !reader.reads_all() {
            let own = self.stores.get(&reader.account())?;
            if is_everyones(&note) {
                note.seen = own.seen.contains(&kept.turn);
                if own.cleared.contains(&kept.turn) {
                    return None;
                }
            }
            note.banner = note.urgency == Urgency::Critical && !note.seen;
            note = note.told_to(reader.account());
        }
        Some(note)
    }

    /// The picture of number `id` of what `account` has.
    pub fn picture(&self, account: u32, id: u64) -> io::Result<(fs::File, u32)> {
        let (home, _) = self.find(account, id).map_err(io::Error::other)?;
        self.stores[&home].picture(id)
    }

    /// Takes a press on `action` of number `id`, or on it itself.
    ///
    /// # Errors
    ///
    /// When it is gone, or has no such action.
    pub fn press(
        &mut self,
        desktop: Desktop,
        id: u64,
        action: Option<&str>,
        activation: Option<String>,
        clock: Clock,
    ) -> Result<Vec<Event>, String> {
        let (home, kept) = self.find(desktop.account, id)?;
        let kept = kept.clone();
        let (buttons, open) = (&kept.note.actions, kept.note.open.as_deref());
        let button = |name| buttons.iter().find(|button| Some(button.id.as_str()) == name);
        if action.is_some() && action != open && button(action).is_none() {
            return Err(format!(
                "notification {id} has no action {:?}",
                action.unwrap_or_default()
            ));
        }
        let pressed = action.or(open);
        let told = pressed.filter(|_| button(pressed).is_none_or(|button| button.does.is_none()));
        let answer =
            told.map(|name| Answer { action: Some(name.into()), activation, ..Answer::default() });
        let stays = kept.note.progress.is_some();
        Ok(self.answered(desktop, home, &kept, answer, stays, clock))
    }

    /// Takes the reply `text` to number `id`.
    ///
    /// # Errors
    ///
    /// When it is gone or takes no reply, and when the reply is empty.
    pub fn reply(
        &mut self,
        desktop: Desktop,
        id: u64,
        text: &str,
        clock: Clock,
    ) -> Result<Vec<Event>, String> {
        let (home, kept) = self.find(desktop.account, id)?;
        if kept.note.reply.is_none() {
            return Err(format!("notification {id} takes no reply"));
        }
        let text = clean(text, REPLY_MAX, true);
        if text.is_empty() {
            return Err("the reply is empty".into());
        }
        let kept = kept.clone();
        let answer = Answer { reply: Some(text), ..Answer::default() };
        Ok(self.answered(desktop, home, &kept, Some(answer), false, clock))
    }

    /// What comes of a person's `answer` to `kept`, which is then gone
    /// unless it `stays`.
    fn answered(
        &mut self,
        desktop: Desktop,
        home: u32,
        kept: &Kept,
        answer: Option<Answer>,
        stays: bool,
        clock: Clock,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        if !stays {
            events = self.done_with(desktop.account, vec![(home, kept.clone())], clock);
        }
        if let Some(answer) = answer {
            // The answer says that it is done with.
            events.retain(|event| !matches!(event, Event::Closed { .. }));
            let ear = Ear { owner: kept.owner.clone(), process: kept.note.process };
            // The system's programs have many people's answers.
            let whose = ear.owner.is_the_system();
            let answer = Answer {
                id: kept.note.id,
                key: kept.note.key.clone(),
                account: whose.then_some(desktop.account),
                session: whose.then_some(desktop.session),
                ..answer
            };
            events.push(Event::Answered(ear, answer));
        }
        events
    }

    /// Has `account` be done with `these`: its own are gone, and the
    /// system's are for this account alone.
    fn done_with(&mut self, account: u32, these: Vec<(u32, Kept)>, clock: Clock) -> Vec<Event> {
        let ids: BTreeSet<u64> = these.iter().map(|(_, kept)| kept.note.id).collect();
        let everyones: Vec<u64> = these
            .iter()
            .filter(|(_, kept)| is_everyones(&kept.note))
            .map(|(_, kept)| kept.turn)
            .collect();
        if let Some(store) = self.stores.get_mut(&account) {
            store.remove_where(clock, |k| !is_everyones(&k.note) && ids.contains(&k.note.id));
            if !everyones.is_empty() {
                store.cleared.extend(everyones);
                store.marked(clock);
            }
        }
        self.forget_marks();
        if ids.is_empty() {
            return Vec::new();
        }
        let closed = these.into_iter().map(|(_, kept)| Event::Closed {
            id: kept.note.id,
            key: kept.note.key,
            ear: Ear { owner: kept.owner, process: kept.note.process },
        });
        let gone = Event::Desktops(account, Told::Gone(ids.into_iter().collect()));
        std::iter::once(gone).chain(closed).collect()
    }

    /// Forgets the marks on those of the system's that are gone for all.
    fn forget_marks(&mut self) {
        let turns: BTreeSet<u64> = self.stores[&ROOT].kept().iter().map(|k| k.turn).collect();
        for store in self.stores.values_mut() {
            store.cleared.retain(|turn| turns.contains(turn));
            store.seen.retain(|turn| turns.contains(turn));
        }
    }

    /// Has `account` be done with those numbered `ids` of what it has.
    pub fn clear(&mut self, account: u32, ids: &[u64], clock: Clock) -> Vec<Event> {
        let ids: BTreeSet<u64> = ids.iter().copied().collect();
        self.clear_where(account, clock, |kept| ids.contains(&kept.note.id))
    }

    /// Has `account` be done with all but what shows how far something is.
    pub fn clear_all(&mut self, account: u32, clock: Clock) -> Vec<Event> {
        self.clear_where(account, clock, |kept| kept.note.progress.is_none())
    }

    fn clear_where(
        &mut self,
        account: u32,
        clock: Clock,
        cleared: impl Fn(&Kept) -> bool,
    ) -> Vec<Event> {
        let these = self.of(account).filter(|(_, kept)| cleared(kept));
        let these = these.map(|(home, kept)| (home, kept.clone())).collect();
        self.done_with(account, these, clock)
    }

    /// The person of `account` has seen what it has.
    pub fn seen(&mut self, account: u32, clock: Clock) {
        let everyones = self.of(account).filter(|(_, kept)| is_everyones(&kept.note));
        let turns: BTreeSet<u64> = everyones.map(|(_, kept)| kept.turn).collect();
        if let Some(store) = self.stores.get_mut(&account) {
            store.see(clock, |kept| !is_everyones(&kept.note));
            if !turns.is_subset(&store.seen) {
                store.seen.extend(turns);
                store.marked(clock);
            }
        }
        self.forget_marks();
    }

    /// Whether a window fills a screen of `desktop`'s.
    pub fn full_screen(&mut self, desktop: Desktop, on: bool, clock: Clock) {
        self.load(desktop.account, clock).full_screen(desktop.session, on);
    }

    /// The settings of `account`.
    pub fn settings(&mut self, account: u32, clock: Clock) -> Settings {
        self.load(account, clock);
        self.stores[&account].settings(clock.seconds(), &self.zone)
    }

    /// Changes one of the settings of `account`.
    ///
    /// # Errors
    ///
    /// Why it is not changed.
    pub fn set(
        &mut self,
        account: u32,
        change: Change,
        clock: Clock,
    ) -> Result<Vec<Event>, String> {
        self.load(account, clock);
        let Some(store) = self.stores.get_mut(&account) else { return Ok(Vec::new()) };
        let gone = store.change(change, clock, &self.zone)?;
        let gone = gone.into_iter().map(|kept| (account, kept)).collect();
        Ok(self.gone(gone))
    }

    /// Notes a desktop that came: the settings it is told first.
    pub fn desktop_came(&mut self, desktop: Desktop, clock: Clock) -> Settings {
        self.load(desktop.account, clock);
        let store = self.stores.get_mut(&desktop.account);
        store.map_or_default(|store| store.desktop_came(clock.seconds(), &self.zone))
    }

    /// Notes that a desktop is gone.
    pub fn desktop_went(&mut self, desktop: Desktop, clock: Clock) {
        if let Some(store) = self.stores.get_mut(&desktop.account) {
            store.desktop_went(desktop.session, clock.now);
        }
    }

    /// Forgets all of `account`, which is no more.
    ///
    /// # Errors
    ///
    /// For root's, which is the system's.
    pub fn forget(&mut self, account: u32, clock: Clock) -> Result<(), String> {
        if account == ROOT {
            return Err("the system's notifications are not forgotten".into());
        }
        self.load(account, clock);
        if let Some(store) = self.stores.remove(&account) {
            store.erase();
        }
        Ok(())
    }

    /// Does what is due: shows what waited for its time, to those who are
    /// there to see it, and tells of settings that hold no more.
    pub fn tick(&mut self, clock: Clock) -> Vec<Event> {
        let mut events = Vec::new();
        let accounts: Vec<u32> = self.stores.keys().copied().collect();
        for account in accounts {
            let Some(store) = self.stores.get_mut(&account) else { continue };
            let mut gone = store.make_room(clock);
            if account != ROOT && store.forgets_at().is_some_and(|at| at <= clock.now) {
                gone.extend(store.forget_session(clock, &self.zone));
            }
            let there = store.desktops > 0;
            let due = if there || account == ROOT {
                store.take_due(clock, &self.zone)
            } else {
                Due::default()
            };
            events.extend(self.gone(gone.into_iter().map(|kept| (account, kept)).collect()));
            for (at, Timed { mut note, owner, .. }) in due.shown {
                note.time = super::rfc3339(at);
                events.extend(self.arrive(&[account], note, &owner, None, clock));
            }
            if there && !due.missed.is_empty() {
                let missed = u32::try_from(due.missed.len()).unwrap_or(u32::MAX);
                events.push(Event::Desktops(account, Told::Missed(missed)));
            }
        }
        for (&account, store) in self.stores.iter_mut().filter(|(_, store)| store.desktops > 0) {
            let news = store.news(clock.seconds(), &self.zone);
            // The settings name a sender before its notification comes.
            events.splice(0..0, news.into_iter().map(|told| Event::Desktops(account, told)));
        }
        events
    }

    /// When there is something to do next, if nobody asks for anything.
    pub fn wakes(&self, clock: Clock) -> Option<Instant> {
        let at = clock.seconds();
        let stores = || self.stores.iter();
        let read = stores().filter(|(account, store)| store.desktops > 0 || **account == ROOT);
        let moments = read.filter_map(|(_, store)| store.next_moment(at, &self.zone));
        let by_the_clock = moments.min().map(|moment| {
            let wait = Duration::from_secs(moment.saturating_sub(at).unsigned_abs());
            clock.now + wait.min(CLOCK_WAIT)
        });
        let written = stores().filter_map(|(_, store)| store.write_at());
        let forgotten = stores().filter(|(account, _)| **account != ROOT);
        let forgotten = forgotten.filter_map(|(_, store)| store.forgets_at());
        written.chain(forgotten).chain(by_the_clock).min()
    }

    /// Writes the stores whose time to be written came by `now`.
    pub fn write(&mut self, now: Instant) {
        let due = |store: &&mut Store| store.write_at().is_some_and(|at| at <= now);
        self.stores.values_mut().filter(due).for_each(|store| store.write(now));
    }

    /// Writes all that is not written yet.
    pub fn write_all(&mut self, now: Instant) {
        let due = |store: &&mut Store| store.write_at().is_some();
        self.stores.values_mut().filter(due).for_each(|store| store.write(now));
    }
}

#[cfg(test)]
#[path = "accounts_tests.rs"]
mod tests;
