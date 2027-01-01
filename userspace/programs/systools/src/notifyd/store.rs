// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What notifyd keeps of one account: its notifications, those that wait
//! for a time, its settings, and their files (ADR 1205).
//!
//! The files are in a folder of the account's that root alone enters:
//! `kept.json`, `timed.json`, `settings.json`, and `pictures/NUMBER`. Each
//! is written whole beside the old one and renamed over it. Pictures go to
//! the disk as they come and are read from it, so none stays in memory. A
//! file that does not read is set aside as `NAME.unread`, with a line in
//! the log, and the account goes on without it.
//!
//! An account that keeps its history for the session or not at all has
//! nothing of a notification on the disk: its pictures are in a folder of
//! notifyd's in `/system/live`, which is memory. What it cleared and saw of
//! the system's is remembered all the same, as numbers in `settings.json`.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use notifications::{
    App, Change, Group, History, KEPT, KEPT_EACH, NAME_MAX, Notification, PICTURE_MAX, Picture,
    Settings, Show, TIMED, TIMED_EACH, Told, Urgency, clean,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::Clock;
use super::quiet::{Hand, Quieting, Turn};
use super::senders::Owner;
use super::times::{DAY, Due, Timed, take_due};
use crate::util;

/// How long notifications are kept, in seconds.
const KEPT_TIME: i64 = 14 * DAY;

/// The most bytes an account's notifications take, with their pictures, and
/// the most that the pictures of those that wait for a time take.
const SIZE_MAX: u64 = 16 * 1024 * 1024;

/// How long a change waits to be written, with those that follow it.
const WRITE_AFTER: Duration = Duration::from_secs(5);

/// How long what could not be written waits to be tried again.
const WRITE_AGAIN: Duration = Duration::from_secs(60);

/// The largest file that is read, in bytes. The longest texts that all of an
/// account's notifications can have are less than half of it.
const FILE_MAX: u64 = 8 * 1024 * 1024;

/// The most senders an account's settings hold. A program may take a new
/// name each time, so those the person chose nothing about make room.
const GROUPS_MAX: usize = 256;

/// The most bytes that the names of those senders have together. The
/// settings are told as one line, and with these, each byte escaped, and
/// all that is said of each sender, it stays below
/// [`notifications::LINE_MAX`].
const NAMES_MAX: usize = 7 * 1024;

/// What the line of the settings has of a kind that is off beside its ID,
/// with its part of the list that it stands in.
const KIND_MORE: usize = 8;

/// A sender's notifications beyond this many in [`CROWD_TIME`] show no
/// banner.
const CROWD: usize = 4;
/// See [`CROWD`].
const CROWD_TIME: Duration = Duration::from_secs(60);

/// How many notifications of an app ask the person whether they want them.
const ASKED: u8 = 2;

const KEPT_FILE: &str = "kept.json";
const TIMED_FILE: &str = "timed.json";
const SETTINGS_FILE: &str = "settings.json";
const PICTURES: &str = "pictures";

/// A notification that is kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// It, with its number.
    pub note: Notification,
    /// Who sent it.
    pub owner: Owner,
    /// Which it was of all that ever came, by which lists are in order, and
    /// by which an account remembers what it did with one of the system's:
    /// one that comes again in its place has another.
    pub turn: u64,
    /// When it came, in seconds since 1970.
    pub came: i64,
    /// The bytes it takes, its picture's among them.
    #[serde(skip)]
    size: u64,
}

impl Kept {
    /// `note` of `owner`'s, which came at `came` as number `turn` of all.
    pub fn new(note: Notification, owner: Owner, turn: u64, came: i64) -> Kept {
        let mut kept = Kept { note, owner, turn, came, size: 0 };
        kept.weigh();
        kept
    }

    fn weigh(&mut self) {
        let text = serde_json::to_vec(&self.note).map_or(0, |line| line.len() as u64);
        self.size = text + self.note.picture.map_or(0, |picture| u64::from(picture.bytes));
    }

    fn is_of(&self, owner: &Owner, key: Option<&str>) -> bool {
        key.is_some() && self.owner == *owner && self.note.key.as_deref() == key
    }
}

/// How a notification shows to an account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Showing {
    /// As a banner.
    pub banner: bool,
    /// How many of its sender's, and it, came too fast for one.
    pub crowded: u32,
    /// The person has not said whether they want this app's.
    pub asks: bool,
    /// It stays in the account's list.
    pub kept: bool,
}

/// What `kept.json` holds.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct KeptFile {
    kept: Vec<Kept>,
}

/// What `settings.json` holds.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct SettingsFile {
    settings: Settings,
    hand: Option<Hand>,
    turn: Option<Turn>,
    asked: BTreeMap<Group, u8>,
    cleared: BTreeSet<u64>,
    seen: BTreeSet<u64>,
}

/// Which files are to be written.
#[derive(Clone, Copy, Debug, Default)]
struct Unwritten {
    kept: bool,
    timed: bool,
    settings: bool,
}

/// One sender's notifications of the last minute.
#[derive(Debug, Default)]
struct Crowd {
    times: VecDeque<Instant>,
    crowded: u32,
}

/// One account's.
#[derive(Debug)]
pub struct Store {
    /// The account's folder on the disk.
    folder: PathBuf,
    /// Its pictures' folder when nothing goes to the disk.
    live: PathBuf,
    /// Oldest first.
    kept: Vec<Kept>,
    /// The turns of the system's that the account is done with.
    pub cleared: BTreeSet<u64>,
    /// The turns of the system's that the person has seen.
    pub seen: BTreeSet<u64>,
    timed: Vec<Timed>,
    /// When the first of `timed` is due.
    soonest: Option<i64>,
    /// The settings, without what holds now by them.
    settings: Settings,
    quiet: Quieting,
    /// How many of each app's asked the person about it.
    asked: BTreeMap<Group, u8>,
    crowds: HashMap<Owner, Crowd>,
    /// How many came without a banner since do not disturb went on.
    held: u32,
    /// The settings the desktops were told last.
    told: Settings,
    /// The desktops connected.
    pub desktops: usize,
    /// Since when none is.
    away: Instant,
    unwritten: Unwritten,
    write_at: Option<Instant>,
    /// A file could not be written, which the log says once.
    failed: bool,
}

impl Store {
    /// Reads the account's store in `folder`, whose pictures are in `live`
    /// when they are not to be on the disk.
    pub fn read(folder: PathBuf, live: PathBuf, clock: Clock, zone: &TimeZone) -> Store {
        let SettingsFile { mut settings, hand, turn, asked, cleared, seen } =
            read_or_set_aside(&folder, SETTINGS_FILE);
        settings.do_not_disturb.now = None;
        settings.do_not_disturb.turned = None;
        settings.apps.entry(Group::System).or_default().may_be_critical = true;
        let mut store = Store {
            folder,
            live,
            kept: Vec::new(),
            cleared,
            seen,
            timed: Vec::new(),
            soonest: None,
            settings,
            quiet: Quieting { hand, turn, ..Quieting::default() },
            asked,
            crowds: HashMap::new(),
            held: 0,
            told: Settings::default(),
            desktops: 0,
            away: clock.now,
            unwritten: Unwritten::default(),
            write_at: None,
            failed: false,
        };
        if store.settings.history == History::Kept {
            store.kept = read_or_set_aside::<KeptFile>(&store.folder, KEPT_FILE).kept;
            store.kept.iter_mut().for_each(Kept::weigh);
            store.timed = read_or_set_aside(&store.folder, TIMED_FILE);
            store.timed.truncate(TIMED);
            store.make_room(clock);
            store.drop_strays();
        }
        store.plan(zone);
        store
    }

    /// The highest number it holds, which no notification gets again.
    pub fn highest(&self) -> u64 {
        let kept = self.kept.iter().map(|kept| kept.turn.max(kept.note.id));
        let timed = self.timed.iter().map(|timed| timed.note.id);
        let marked = self.cleared.iter().chain(&self.seen).copied();
        kept.chain(timed).chain(marked).max().unwrap_or(0)
    }

    /// What is kept, oldest first.
    pub fn kept(&self) -> &[Kept] {
        &self.kept
    }

    /// The notification numbered `id`.
    pub fn find(&self, id: u64) -> Option<&Kept> {
        self.kept.iter().find(|kept| kept.note.id == id)
    }

    /// The number of the kept one of `owner`'s that one with the key `key`,
    /// or that replaces number `replaces`, takes the place of.
    pub fn place(&self, owner: &Owner, key: Option<&str>, replaces: Option<u64>) -> Option<u64> {
        let of_key = self.kept.iter().find(|kept| kept.is_of(owner, key));
        let numbered = replaces.and_then(|id| self.find(id)).filter(|kept| kept.owner == *owner);
        of_key.or(numbered).map(|kept| kept.note.id)
    }

    /// The same for one that waits for its time.
    pub fn timed_place(
        &self,
        owner: &Owner,
        key: Option<&str>,
        replaces: Option<u64>,
    ) -> Option<u64> {
        let theirs = || self.timed.iter().map(|timed| &timed.note).zip(&self.timed);
        let theirs = || theirs().filter(|(_, timed)| timed.owner == *owner).map(|(note, _)| note);
        let of_key = theirs().find(|note| key.is_some() && note.key.as_deref() == key);
        of_key.or_else(|| theirs().find(|note| Some(note.id) == replaces)).map(|note| note.id)
    }

    /// Keeps `kept`, with its picture's bytes unless they are there already,
    /// in the place of the one with its number or its owner's key. Returns
    /// those of other numbers that are gone for it.
    pub fn keep(&mut self, mut kept: Kept, picture: Option<&[u8]>, clock: Clock) -> Vec<Kept> {
        let id = kept.note.id;
        let mut gone = self.make_way(&kept.owner, &kept.note, clock);
        kept.note.picture = self.with_picture(&kept.note, picture);
        self.kept.push(kept);
        gone.extend(self.make_room(clock));
        gone.retain(|other| other.note.id != id);
        self.changed(clock).kept = true;
        gone
    }

    /// Takes out what `note` of `owner`'s takes the place of: the one with
    /// its number or its key. Returns it.
    pub fn make_way(&mut self, owner: &Owner, note: &Notification, clock: Clock) -> Vec<Kept> {
        let key = note.key.as_deref();
        self.remove_where(clock, |other| other.note.id == note.id || other.is_of(owner, key))
    }

    /// Writes the picture of `note` that came with it, if one did, and says
    /// what the notification has then.
    fn with_picture(&self, note: &Notification, picture: Option<&[u8]>) -> Option<Picture> {
        if let Some(bytes) = picture
            && let Err(error) = self.write_picture(note.id, bytes)
        {
            let why = util::strip_os_error(&error);
            eprintln!("<4>notifyd: notification {} shows without its picture: {why}", note.id);
            return None;
        }
        note.picture
    }

    /// Puts the progress that `note` has on the kept one of its number, and
    /// leaves all else of it as it is but the process, which hears the
    /// answers.
    pub fn set_progress(&mut self, note: &Notification, clock: Clock) {
        if let Some(kept) = self.kept.iter_mut().find(|kept| kept.note.id == note.id) {
            (kept.note.progress, kept.note.process) = (note.progress, note.process);
            self.changed(clock).kept = true;
        }
    }

    /// Takes out the kept ones that `gone` names, with their pictures.
    pub fn remove_where(&mut self, clock: Clock, gone: impl Fn(&Kept) -> bool) -> Vec<Kept> {
        if !self.kept.iter().any(&gone) {
            return Vec::new();
        }
        let (removed, kept) = std::mem::take(&mut self.kept).into_iter().partition(gone);
        self.kept = kept;
        let removed: Vec<Kept> = removed;
        for kept in &removed {
            self.drop_picture_unless_used(kept.note.id);
        }
        self.changed(clock).kept = true;
        removed
    }

    /// Takes back what `owner` sent with the key `key`, shown and not yet
    /// shown. Returns the kept ones.
    pub fn take_back(
        &mut self,
        owner: &Owner,
        key: &str,
        clock: Clock,
        zone: &TimeZone,
    ) -> Vec<Kept> {
        let removed = self.remove_where(clock, |kept| kept.is_of(owner, Some(key)));
        self.remove_timed(clock, zone, |timed| {
            timed.owner == *owner && timed.note.key.as_deref() == Some(key)
        });
        removed
    }

    fn remove_timed(&mut self, clock: Clock, zone: &TimeZone, gone: impl Fn(&Timed) -> bool) {
        if !self.timed.iter().any(&gone) {
            return;
        }
        let (removed, timed): (Vec<Timed>, _) =
            std::mem::take(&mut self.timed).into_iter().partition(gone);
        self.timed = timed;
        for timed in &removed {
            self.drop_picture_unless_used(timed.note.id);
        }
        self.changed(clock).timed = true;
        self.plan(zone);
    }

    /// Has `timed` wait for its time, in the place of the one with its
    /// number or its owner's key.
    ///
    /// # Errors
    ///
    /// When as many wait as may, or their pictures take as much as they may.
    pub fn wait_for_time(
        &mut self,
        mut timed: Timed,
        picture: Option<&[u8]>,
        clock: Clock,
        zone: &TimeZone,
    ) -> Result<(), String> {
        let (id, key) = (timed.note.id, timed.note.key.clone());
        let replaced = |other: &Timed| {
            other.note.id == id
                || (key.is_some() && other.owner == timed.owner && other.note.key == key)
        };
        let others = || self.timed.iter().filter(|other| !replaced(other));
        if others().filter(|other| other.owner == timed.owner).count() >= TIMED_EACH {
            return Err(format!("{TIMED_EACH} notifications of one sender wait at most"));
        }
        if others().count() >= TIMED {
            return Err(format!("{TIMED} notifications of an account wait at most"));
        }
        let size = |one: &Timed| one.note.picture.map_or(0, |picture| u64::from(picture.bytes));
        if others().chain([&timed]).map(size).sum::<u64>() > SIZE_MAX {
            return Err("the pictures of an account's that wait take too much with this one".into());
        }
        self.remove_timed(clock, zone, replaced);
        timed.note.picture = self.with_picture(&timed.note, picture);
        self.timed.push(timed);
        self.changed(clock).timed = true;
        self.plan(zone);
        Ok(())
    }

    /// Takes those that are due, for a reader who is there.
    pub fn take_due(&mut self, clock: Clock, zone: &TimeZone) -> Due {
        // The clock was ahead by a day and more when these last showed, and
        // was set back: they would not show again until it comes so far.
        let ahead = |timed: &Timed| timed.done > clock.seconds() + DAY;
        if self.timed.iter().any(ahead) {
            for timed in self.timed.iter_mut().filter(|timed| ahead(timed)) {
                timed.done = clock.seconds();
            }
            self.changed(clock).timed = true;
            self.plan(zone);
        }
        if self.soonest.is_none_or(|soonest| soonest > clock.seconds()) {
            return Due::default();
        }
        let due = take_due(&mut self.timed, clock.seconds(), zone);
        for id in &due.missed {
            self.drop_picture_unless_used(*id);
        }
        self.changed(clock).timed = true;
        self.plan(zone);
        due
    }

    /// Works out when the first timed one is due in `zone`.
    pub fn plan(&mut self, zone: &TimeZone) {
        self.soonest = self.timed.iter().filter_map(|timed| timed.due(zone)).min();
    }

    /// The next moment after `at` at which something of it is due by the
    /// clock, for an account whose reader is there.
    pub fn next_moment(&self, at: i64, zone: &TimeZone) -> Option<i64> {
        let quiet = self.quiet.next_change(&self.settings.do_not_disturb, at, zone);
        self.soonest.into_iter().chain(quiet).min()
    }

    /// How `note` of `owner`'s shows to the account, or none if the person
    /// wants none of the sender's or none of its kind; counts it.
    pub fn shows(
        &mut self,
        note: &Notification,
        owner: &Owner,
        clock: Clock,
        zone: &TimeZone,
    ) -> Option<Showing> {
        let group = note.group();
        let (now, critical) = (clock.now, note.urgency == Urgency::Critical);
        let chosen = self.app(&group, clock);
        let show = chosen.show;
        // The system's critical ones show whatever is chosen.
        let show = if critical && group == Group::System { Some(Show::Banner) } else { show };
        let is_off = note.kind.as_ref().is_some_and(|kind| chosen.kinds_off.contains(kind));
        if show == Some(Show::Off) || is_off {
            return None;
        }
        let asks = show.is_none() && matches!(group, Group::App(_)) && self.asks(&group, clock);
        let quiet = self.quiet.now(&self.settings.do_not_disturb, clock.seconds(), zone).is_some();
        let wanted = note.urgency != Urgency::Low && show != Some(Show::Center);
        let crowded = if wanted && (critical || !quiet) { self.crowded(owner, now) } else { 0 };
        let banner = wanted && (critical || !quiet) && crowded == 0;
        if quiet && !banner {
            self.held = self.held.saturating_add(1);
        }
        let kept = self.settings.history != History::Off || banner;
        Some(Showing { banner, crowded, asks, kept })
    }

    /// Whether `note` of the system's is hidden from the account, which
    /// turned the system's off.
    pub fn hides(&self, note: &Notification) -> bool {
        let system = self.settings.apps.get(&Group::System);
        note.urgency != Urgency::Critical
            && system.is_some_and(|system| system.show == Some(Show::Off))
    }

    /// Notes whether an app's manifest lets it send critical ones.
    pub fn may_be_critical(&mut self, group: &Group, may: bool, clock: Clock) {
        if self.app(group, clock).may_be_critical != may
            && let Some(app) = self.settings.apps.get_mut(group)
        {
            app.may_be_critical = may;
            self.changed(clock).settings = true;
        }
    }

    /// Whether the person lets the critical ones of `group` count as such.
    pub fn lets_be_critical(&self, group: &Group) -> bool {
        self.settings.apps.get(group).is_none_or(|app| app.critical)
    }

    /// The person's choice about `group`, which the settings name from now
    /// on, as they have its notifications.
    fn app(&mut self, group: &Group, clock: Clock) -> App {
        if let Some(app) = self.settings.apps.get(group) {
            return app.clone();
        }
        while !self.has_room_for(group) {
            let idle = |(group, app): (&Group, &App)| {
                let chosen = app.show.is_some() || !app.critical || !app.kinds_off.is_empty();
                let kept = self.kept.iter().any(|kept| kept.note.group() == *group);
                (!chosen && !kept && *group != Group::System).then(|| group.clone())
            };
            let Some(idle) = self.settings.apps.iter().find_map(idle) else {
                return App::default();
            };
            self.settings.apps.remove(&idle);
            self.asked.remove(&idle);
        }
        self.settings.apps.insert(group.clone(), App::default());
        self.changed(clock).settings = true;
        App::default()
    }

    /// Whether the settings can name `group` as well.
    fn has_room_for(&self, group: &Group) -> bool {
        let names = self.names() + group.to_string().len();
        self.settings.apps.len() < GROUPS_MAX && names <= NAMES_MAX
    }

    /// How many bytes the settings have of names, of senders and of their
    /// kinds that are off.
    fn names(&self) -> usize {
        let apps = &self.settings.apps;
        let kinds = apps.values().flat_map(|app| &app.kinds_off).map(|kind| kind.len() + KIND_MORE);
        apps.keys().map(|group| group.to_string().len()).chain(kinds).sum()
    }

    /// Whether another one of the app `group` asks the person about it.
    fn asks(&mut self, group: &Group, clock: Clock) -> bool {
        // An app that the settings have no room for never asks, as that
        // would not end.
        let known = self.settings.apps.contains_key(group);
        let asked = self.asked.get(group).copied().unwrap_or(0);
        if !known || asked >= ASKED {
            return false;
        }
        self.asked.insert(group.clone(), asked + 1);
        self.changed(clock).settings = true;
        true
    }

    /// Counts one more banner of `owner`'s: 0 if there is one for it, or how
    /// many had none since the last.
    fn crowded(&mut self, owner: &Owner, now: Instant) -> u32 {
        let recent = |at: &Instant| now.saturating_duration_since(*at) < CROWD_TIME;
        self.crowds.retain(|_, crowd| crowd.times.back().is_some_and(recent));
        let crowd = self.crowds.entry(owner.clone()).or_default();
        // The last [`CROWD`] tell whether there is room for a banner.
        while crowd.times.len() > CROWD || crowd.times.front().is_some_and(|at| !recent(at)) {
            crowd.times.pop_front();
        }
        crowd.crowded = if crowd.times.len() < CROWD { 0 } else { crowd.crowded + 1 };
        crowd.times.push_back(now);
        crowd.crowded
    }

    /// Changes one of the settings. Returns the kept ones that are gone by
    /// it.
    ///
    /// # Errors
    ///
    /// Why the change is none that can be made.
    pub fn change(
        &mut self,
        change: Change,
        clock: Clock,
        zone: &TimeZone,
    ) -> Result<Vec<Kept>, String> {
        let mut gone = Vec::new();
        let quiet = &mut self.settings.do_not_disturb;
        match change {
            Change::DoNotDisturb(to) => {
                self.quiet.turns(to, None, quiet, (clock.seconds(), zone));
            }
            Change::DoNotDisturbFor { to, client } => {
                self.quiet.turns(to, Some(client), quiet, (clock.seconds(), zone));
            }
            Change::DoNotDisturbBack => {
                if !self.quiet.turns_back() {
                    return Err("do not disturb was not turned by hand since".into());
                }
            }
            Change::Schedule(mut schedule) => {
                schedule.as_ref().map_or(Ok(()), notifications::Schedule::check)?;
                if matches!(self.quiet.hand, Some(Hand::Off(_))) {
                    // It was off for a stretch of the old schedule.
                    (self.quiet.hand, self.quiet.turn) = (None, None);
                }
                if let Some(schedule) = &mut schedule {
                    // As many as were sent would be kept and told.
                    schedule.days.sort_unstable();
                    schedule.days.dedup();
                }
                quiet.schedule = schedule;
            }
            Change::FullScreen(on) => quiet.full_screen = on,
            Change::History(history) => gone = self.set_history(history, clock),
            Change::Show { app, show } => {
                self.chosen(&app, clock)?.show = Some(show);
                for kept in self.kept.iter_mut().filter(|kept| kept.note.asks) {
                    if kept.note.group() == app {
                        kept.note.asks = false;
                        self.unwritten.kept = true;
                    }
                }
            }
            Change::Critical { app: Group::System, .. } => {
                return Err("the system's critical notifications always count as such".into());
            }
            Change::Critical { app, on } => self.chosen(&app, clock)?.critical = on,
            Change::Kind { app, kind, on } => self.set_kind(&app, kind, on, clock)?,
        }
        self.changed(clock).settings = true;
        Ok(gone)
    }

    /// Has the notices of `group` that are of `kind` come, or not.
    fn set_kind(
        &mut self,
        group: &Group,
        kind: String,
        on: bool,
        clock: Clock,
    ) -> Result<(), String> {
        notifications::check_kind(&kind)?;
        if !matches!(group, Group::App(_)) {
            return Err("only an app has kinds of notices".into());
        }
        let has_room = self.names() + kind.len() + KIND_MORE <= NAMES_MAX;
        let app = self.chosen(group, clock)?;
        if on {
            app.kinds_off.remove(&kind);
        } else if !app.kinds_off.contains(&kind) {
            if !has_room || app.kinds_off.len() >= notifications::KINDS_MAX {
                return Err("the settings have no room for another kind of notices".into());
            }
            app.kinds_off.insert(kind);
        }
        Ok(())
    }

    /// The settings of `group`, for the person to change.
    fn chosen(&mut self, group: &Group, clock: Clock) -> Result<&mut App, String> {
        if let Group::Program(name) = group
            && clean(name, NAME_MAX, false) != *name
        {
            return Err("no program has such a name".into());
        }
        self.app(group, clock);
        let full = || "the settings have no room for another sender".to_string();
        self.settings.apps.get_mut(group).ok_or_else(full)
    }

    /// Keeps the history as `history` says from now on: what may not be on
    /// the disk leaves it, and what is not kept is gone.
    fn set_history(&mut self, history: History, clock: Clock) -> Vec<Kept> {
        let from = self.pictures();
        self.settings.history = history;
        let to = self.pictures();
        if from != to {
            for id in self.pictured() {
                let moved = fs::read(from.join(id.to_string()))
                    .and_then(|bytes| self.write_picture(id, &bytes));
                if let Err(error) = moved {
                    eprintln!("<4>notifyd: the picture of notification {id} is lost: {error}");
                }
            }
            remove_folder(&from);
        }
        if history != History::Kept {
            for name in [KEPT_FILE, TIMED_FILE] {
                remove_file(&self.folder.join(name));
            }
        }
        let gone =
            if history == History::Off { self.remove_where(clock, |_| true) } else { Vec::new() };
        let unwritten = self.changed(clock);
        (unwritten.kept, unwritten.timed) = (true, true);
        gone
    }

    /// Takes the word of session `session`'s desktop whether a window fills
    /// a screen.
    pub fn full_screen(&mut self, session: u64, on: bool) {
        self.quiet.full_screen(session, on);
    }

    /// The settings, with what holds at `at` by them.
    pub fn settings(&self, at: i64, zone: &TimeZone) -> Settings {
        let mut settings = self.settings.clone();
        let now = self.quiet.now(&settings.do_not_disturb, at, zone);
        settings.do_not_disturb.turned = self.quiet.turned(now.is_some(), at);
        settings.do_not_disturb.now = now;
        settings
    }

    /// Notes a desktop of the account's, which is told the settings.
    pub fn desktop_came(&mut self, at: i64, zone: &TimeZone) -> Settings {
        self.desktops += 1;
        self.told = self.settings(at, zone);
        if self.told.do_not_disturb.now.is_none() {
            // It was over while nobody was there to be told.
            self.held = 0;
        }
        self.told.clone()
    }

    /// Notes that session `session`'s desktop is gone.
    pub fn desktop_went(&mut self, session: u64, now: Instant) {
        // None is counted once its account was forgotten under it.
        self.desktops = self.desktops.saturating_sub(1);
        self.away = now;
        self.quiet.full_screen(session, false);
    }

    /// What the account's desktops are to be told of its settings.
    pub fn news(&mut self, at: i64, zone: &TimeZone) -> Vec<Told> {
        let mut news = Vec::new();
        self.quiet.forget_over(at);
        let settings = self.settings(at, zone);
        let quiet = settings.do_not_disturb.now.is_some();
        if settings != self.told {
            self.told = settings.clone();
            news.push(Told::Settings(Box::new(settings)));
        }
        if !quiet && self.held > 0 {
            news.push(Told::QuietOver(std::mem::take(&mut self.held)));
        }
        news
    }

    /// When an account that keeps nothing past its session is let go of
    /// what is kept, if it is to be.
    pub fn forgets_at(&self) -> Option<Instant> {
        let holds = !self.kept.is_empty() || !self.timed.is_empty();
        let away = holds && self.desktops == 0 && self.settings.history != History::Kept;
        away.then_some(self.away + super::SESSION_OVER)
    }

    /// Lets go of all that is kept, as the session is over.
    pub fn forget_session(&mut self, clock: Clock, zone: &TimeZone) -> Vec<Kept> {
        self.remove_timed(clock, zone, |_| true);
        self.remove_where(clock, |_| true)
    }

    /// Whether nothing would be lost if it were read anew when it is next
    /// asked for.
    pub fn is_on_the_disk(&self) -> bool {
        let held = self.settings.history != History::Kept
            && (!self.kept.is_empty() || !self.timed.is_empty());
        self.write_at.is_none() && !held
    }

    /// When it is to be written.
    pub fn write_at(&self) -> Option<Instant> {
        self.write_at
    }

    /// What is to be written, for the caller to add to.
    fn changed(&mut self, clock: Clock) -> &mut Unwritten {
        self.write_at.get_or_insert(clock.now + WRITE_AFTER);
        &mut self.unwritten
    }

    /// Notes that what the account saw or cleared of the system's changed.
    pub fn marked(&mut self, clock: Clock) {
        self.changed(clock).settings = true;
    }

    /// Notes that the person has seen the kept ones that are not the
    /// system's.
    pub fn see(&mut self, clock: Clock, is_theirs: impl Fn(&Kept) -> bool) {
        for kept in &mut self.kept {
            if !kept.note.seen && is_theirs(kept) {
                kept.note.seen = true;
                self.unwritten.kept = true;
            }
        }
        if self.unwritten.kept {
            self.changed(clock);
        }
    }

    /// Lets go of what is too old, and of the oldest where there are too
    /// many or they take too much.
    pub fn make_room(&mut self, clock: Clock) -> Vec<Kept> {
        let oldest = clock.seconds() - KEPT_TIME;
        let mut size = 0;
        let mut count = 0;
        let mut each: HashMap<&Owner, usize> = HashMap::new();
        let mut gone = BTreeSet::new();
        for kept in self.kept.iter().rev() {
            let of_owner = each.entry(&kept.owner).or_default();
            let fits = kept.came > oldest
                && *of_owner < KEPT_EACH
                && count < KEPT
                && size + kept.size <= SIZE_MAX;
            if fits {
                *of_owner += 1;
                count += 1;
                size += kept.size;
            } else {
                gone.insert(kept.turn);
            }
        }
        if gone.is_empty() {
            Vec::new()
        } else {
            self.remove_where(clock, |k| gone.contains(&k.turn))
        }
    }

    /// Writes what changed since it was written last.
    pub fn write(&mut self, now: Instant) {
        self.write_at = None;
        let unwritten = std::mem::take(&mut self.unwritten);
        let on_the_disk = self.settings.history == History::Kept;
        let mut written = Ok(());
        if unwritten.settings {
            let mut settings = self.settings.clone();
            settings.do_not_disturb.now = None;
            settings.do_not_disturb.turned = None;
            let (hand, turn) = (self.quiet.hand, self.quiet.turn.clone());
            let asked = self.asked.clone();
            let (cleared, seen) = (self.cleared.clone(), self.seen.clone());
            let file = SettingsFile { settings, hand, turn, asked, cleared, seen };
            written = self.write_json(SETTINGS_FILE, &file, true);
        }
        if unwritten.kept && on_the_disk {
            let file = KeptFile { kept: self.kept.clone() };
            written = written.and(self.write_json(KEPT_FILE, &file, false));
        }
        if unwritten.timed && on_the_disk {
            written = written.and(self.write_json(TIMED_FILE, &self.timed, false));
        }
        let Err(error) = written else {
            self.failed = false;
            return;
        };
        (self.unwritten, self.write_at) = (unwritten, Some(now + WRITE_AGAIN));
        if !self.failed {
            let folder = self.folder.display();
            eprintln!(
                "<4>notifyd: notifications are not on the disk, and are lost if notifyd ends \
                 now: {folder}: {}",
                util::strip_os_error(&error)
            );
            self.failed = true;
        }
    }

    fn write_json(&self, name: &str, file: &impl Serialize, lasts: bool) -> io::Result<()> {
        make_private(&self.folder)?;
        replace(&self.folder.join(name), &serde_json::to_vec(file)?, lasts)
    }

    /// The picture of number `id`, and how many bytes it has.
    pub fn picture(&self, id: u64) -> io::Result<(File, u32)> {
        let file = File::open(self.pictures().join(id.to_string()))?;
        let bytes = u32::try_from(file.metadata()?.len()).ok().filter(|&len| len <= PICTURE_MAX);
        Ok((file, bytes.ok_or(io::ErrorKind::FileTooLarge)?))
    }

    fn pictures(&self) -> PathBuf {
        match self.settings.history {
            History::Kept => self.folder.join(PICTURES),
            History::Session | History::Off => self.live.clone(),
        }
    }

    fn write_picture(&self, id: u64, bytes: &[u8]) -> io::Result<()> {
        let folder = self.pictures();
        make_private(&folder)?;
        replace(&folder.join(id.to_string()), bytes, false)
    }

    /// The numbers of those that have a picture.
    fn pictured(&self) -> BTreeSet<u64> {
        let kept = self.kept.iter().map(|kept| &kept.note);
        let all = kept.chain(self.timed.iter().map(|timed| &timed.note));
        all.filter(|note| note.picture.is_some()).map(|note| note.id).collect()
    }

    /// Removes the picture of number `id` if no notification has it.
    pub fn drop_picture_unless_used(&self, id: u64) {
        if !self.pictured().contains(&id) {
            remove_file(&self.pictures().join(id.to_string()));
        }
    }

    /// Removes the pictures of no notification, as an end between two
    /// writes leaves them.
    fn drop_strays(&self) {
        let pictured = self.pictured();
        for entry in fs::read_dir(self.pictures()).into_iter().flatten().flatten() {
            let id = entry.file_name().to_str().and_then(|name| name.parse().ok());
            if id.is_none_or(|id: u64| !pictured.contains(&id)) {
                remove_file(&entry.path());
            }
        }
    }

    /// Removes all of it from the disk and from memory.
    pub fn erase(self) {
        remove_folder(&self.folder);
        remove_folder(&self.live);
    }
}

/// Reads the JSON file `name` of `folder`: what is empty if there is none,
/// and if it does not read, which is then set aside.
fn read_or_set_aside<T: DeserializeOwned + Default>(folder: &Path, name: &str) -> T {
    let path = folder.join(name);
    let why = match read_json(&path) {
        Ok(read) => return read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return T::default(),
        Err(error) => error,
    };
    let aside = folder.join(format!("{name}.unread"));
    let kept_at = match fs::rename(&path, &aside) {
        Ok(()) => format!("it is kept as {}", aside.display()),
        Err(error) => format!("it cannot be set aside: {}", util::strip_os_error(&error)),
    };
    eprintln!("<4>notifyd: going on without {}: {why}; {kept_at}", path.display());
    T::default()
}

fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    let mut bytes = Vec::new();
    File::open(path)?.take(FILE_MAX + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > FILE_MAX {
        return Err(io::Error::new(io::ErrorKind::FileTooLarge, "it is too large"));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

/// Makes `folder` and those above it that are missing, for root alone.
pub fn make_private(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

/// Writes `path` whole, for root alone: beside it, and then renamed over it.
/// One that `lasts` is on the disk before, so that a power cut leaves the
/// old one or the new one: what the person chose, but not each notification,
/// as everyone's wait while one is written.
fn replace(path: &Path, bytes: &[u8], lasts: bool) -> io::Result<()> {
    let partial = path.with_added_extension("partial");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    let mut file = options.open(&partial)?;
    file.write_all(bytes)?;
    if lasts {
        file.sync_all()?;
    }
    fs::rename(&partial, path)
}

fn remove_file(path: &Path) {
    log_unless_gone(path, fs::remove_file(path));
}

/// Removes `folder` with all in it.
pub fn remove_folder(folder: &Path) {
    log_unless_gone(folder, fs::remove_dir_all(folder));
}

fn log_unless_gone(path: &Path, removed: io::Result<()>) {
    if let Err(error) = removed
        && error.kind() != io::ErrorKind::NotFound
    {
        let why = util::strip_os_error(&error);
        eprintln!("<4>notifyd: cannot remove {}: {why}", path.display());
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
