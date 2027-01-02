// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each app has in its hands (ADR 1225): files and folders that the
//! person chose for it, dropped on it, or opened with it, each with a number
//! that is the app's alone. It finds number 7 at `/documents/7/NAME`.
//!
//! A number is no secret and gives nobody anything: who asks is known before
//! ([`crate::who`]), and only the list of that app is looked at. It is never
//! given to another file, so that an app that wrote one down finds that file
//! or none. An app that comes back finds its files again; the person takes
//! them back in Settings, and what serves `/documents` looks here at each
//! step, so a file that was taken back is out of its hands at once.
//!
//! What counts is the place. A program that saves puts a new file where the
//! old one was, and that is the same document to the person; one that they
//! moved elsewhere is no longer where the app was let in.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use file_job::why::error;
use file_work::apps::{self, DOCUMENTS, IN_PLACE_MAX};
use file_work::names::{is_same, may_become};
use file_work::plan::Moment;
use file_work::{is_in, is_plain, join, split};
use serde::{Deserialize, Serialize};

use crate::kept::{Asker, Changed};
use crate::who::{App, AppKey};

/// How many files an app that does not run keeps: those it used last.
const KEPT_MAX: usize = 1_000;

/// How many one app has at the most.
const HANDS_MAX: usize = 50_000;

/// How long a move waits for an app that is writing to the file.
const WRITES_FOR: Duration = Duration::from_secs(10);

/// How long a change waits for a move. The rename of a file is over by then;
/// a copy to another drive may not be.
const MOVES_FOR: Duration = Duration::from_secs(1);

/// How many moves are known to those who had a file open before.
const MOVED_MAX: usize = 1_000;

/// A file or folder in an app's hands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Its real path, with no link on the way.
    pub place: String,
    /// Whether it is a folder, with all that is in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folder: bool,
    /// Whether the app may change it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub change: bool,
    /// The names of the files in the same folder that go along with it, to
    /// be read, as subtitles do with a film.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub along: Vec<String>,
    /// When it was handed to the app or used again last.
    pub used: Moment,
    /// Whether it is a copy that docd made for the app, which goes when the
    /// app ends.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub copy: bool,
    /// Whether it is a folder that the app works in at its own path
    /// ([`crate::in_place`]). It is not below `/documents`, by which the app
    /// would have it without its runner.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_place: bool,
    /// Whether such a folder goes off the list once no run of the app has it:
    /// the app gave it back, or the person took it back from one that could not
    /// be ended. Until then it is in the app's reach, and the person sees so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub goes: bool,
}

impl Entry {
    /// What it is called.
    #[must_use]
    pub fn name(&self) -> &str {
        split(&self.place).map_or("", |(_, name)| name)
    }

    /// What the app finds as `name` beside its number: this one, or a file
    /// that goes along with it.
    #[must_use]
    pub fn of(&self, name: &str) -> Option<Entry> {
        let (folder, own) = split(&self.place)?;
        if name == own {
            return Some(self.clone());
        }
        self.along.iter().any(|along| along == name).then(|| Entry {
            place: join(folder, name),
            folder: false,
            change: false,
            along: Vec::new(),
            used: self.used,
            copy: self.copy,
            in_place: false,
            goes: false,
        })
    }

    /// Whether whoever has it has the file or folder at `place` with it, and
    /// may change that if it is to `change`.
    #[must_use]
    pub fn has(&self, place: &str, change: bool) -> bool {
        if self.folder {
            return is_in(place, &self.place) && (self.change || !change);
        }
        let (Some((folder, name)), Some((own, _))) = (split(place), split(&self.place)) else {
            return false;
        };
        folder == own && self.of(name).is_some_and(|is| is.change || !change)
    }

    /// Whether whoever has it would have what is put at `place`, or something
    /// in it.
    fn would_have(&self, place: &str) -> bool {
        let folder = split(&self.place).map_or("/", |(folder, _)| folder);
        let mut along = self.along.iter().map(|along| join(folder, along));
        may_meet(&self.place, place) || along.any(|own| may_meet(&own, place))
    }

    /// Where the app finds it as number `number`.
    #[must_use]
    pub fn path(&self, number: u64) -> String {
        if self.in_place {
            return self.place.clone();
        }
        format!("{DOCUMENTS}/{number}/{}", self.name())
    }
}

/// Whether what is put at `place`, in a folder that is there, may come to be
/// at `own`, in it or around it. It may get another name than `place` says.
fn may_meet(own: &str, place: &str) -> bool {
    fn parts(path: &str) -> impl Iterator<Item = &str> {
        path.split('/').filter(|part| !part.is_empty())
    }
    let (folder, name) = split(place).unwrap_or((place, ""));
    let mut own = parts(own);
    for part in parts(folder) {
        match own.next() {
            None => return true,
            Some(own) if !is_same(own, part) => return false,
            Some(_) => {}
        }
    }
    own.next().is_none_or(|own| may_become(name, own))
}

/// What an app has, and what is written down of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Has {
    /// The number given last.
    last: u64,
    /// The folder its last chooser was left in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chose_in: Option<String>,
    files: BTreeMap<u64, Entry>,
}

/// An app that runs.
#[derive(Debug)]
struct Run {
    key: AppKey,
    /// The numbers it saw since it started, which its `/documents` lists.
    seen: BTreeSet<u64>,
    /// Those it was given a descriptor of.
    open: BTreeSet<u64>,
    /// The folders that its runner put into its view.
    works_in: BTreeSet<u64>,
}

#[derive(Debug, Default)]
struct Table {
    apps: BTreeMap<AppKey, Has>,
    runs: BTreeMap<u64, Run>,
    /// What goes with a run that a docd before this one had: the copies that it
    /// made, and folders in place. Their apps may have ended since.
    old: Vec<(AppKey, u64)>,
}

impl Table {
    /// Whether a run of the app with this key has the folder with this number
    /// in its view.
    fn is_worked_in(&self, key: &AppKey, number: u64) -> bool {
        self.runs.values().any(|run| run.key == *key && run.works_in.contains(&number))
    }
}

/// A file an app names by a path of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The number.
    pub number: u64,
    /// What has it.
    pub entry: Entry,
    /// The path within the entry, which is a folder then; empty for the entry
    /// itself.
    pub beneath: String,
}

impl Found {
    /// Its real path.
    #[must_use]
    pub fn place(&self) -> String {
        match self.beneath.as_str() {
            "" => self.entry.place.clone(),
            beneath => join(&self.entry.place, beneath),
        }
    }
}

/// The files that are moved for an app, and those that are changed, which do
/// not cross: what an app saves while its file gets another name would be a
/// file of the old name that nobody looks at any more.
#[derive(Debug, Default)]
struct Crossing {
    /// The files on their way.
    moving: BTreeSet<String>,
    /// The files and folders in the hands of apps in which something is
    /// changed now, and how many times.
    changing: BTreeMap<String, usize>,
    /// Where files went, with the number of the move, for those who had one
    /// open before.
    moved: VecDeque<(u64, String, String)>,
    /// The number of the last move.
    last: u64,
}

impl Crossing {
    fn is_moving(&self, place: &str) -> bool {
        self.moving.iter().any(|moving| is_in(moving, place))
    }

    fn is_changing(&self, place: &str) -> bool {
        self.changing.keys().any(|changing| is_in(place, changing))
    }
}

/// The lists of [`Crossing`], and what wakes those who wait for them.
type Crossings = Arc<(Mutex<Crossing>, Condvar)>;

/// Something in an app's hands is changed as long as this is there.
#[derive(Debug)]
pub struct Changing {
    crossing: Crossings,
    place: String,
}

impl Drop for Changing {
    fn drop(&mut self) {
        let mut crossing = self.crossing.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(times) = crossing.changing.get_mut(&self.place) {
            *times -= 1;
            if *times == 0 {
                crossing.changing.remove(&self.place);
                self.crossing.1.notify_all();
            }
        }
    }
}

/// What all apps have. Every thread of docd that needs it has it; nobody
/// holds it while a file is waited for.
#[derive(Clone, Debug)]
pub struct Hands {
    table: Arc<Mutex<Table>>,
    /// Whoever holds this may ask for the table, and not the other way round.
    crossing: Crossings,
    /// Told of each app whose list is to be written down.
    changed: Sender<Changed>,
}

impl Hands {
    /// The lists that were written `down`. `changed` hears of each that is to
    /// be written down again.
    #[must_use]
    pub fn new(down: BTreeMap<AppKey, Has>, changed: Sender<Changed>) -> Hands {
        let of = |(key, has): (&AppKey, &Has)| -> Vec<(AppKey, u64)> {
            let of_a_run = has.files.iter().filter(|(_, entry)| entry.copy || entry.goes);
            of_a_run.map(|(number, _)| (key.clone(), *number)).collect()
        };
        let old = down.iter().flat_map(of).collect();
        let table = Table { apps: down, runs: BTreeMap::new(), old };
        Hands { table: Arc::new(Mutex::new(table)), crossing: Arc::default(), changed }
    }

    fn crossing(&self) -> MutexGuard<'_, Crossing> {
        self.crossing.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn table(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self, key: &AppKey) {
        // Nobody writes any more once docd ends.
        let _ = self.changed.send(Changed::Hands(key.clone()));
    }

    /// What is to be written down of an app; none if it has no list.
    #[must_use]
    pub fn to_write(&self, key: &AppKey) -> Option<Has> {
        self.table().apps.get(key).cloned()
    }

    // Handing.

    /// Puts `entries` into the hands of the app with this key, and gives
    /// their numbers in the same order: for what it was handed before with
    /// the same right, the one it has. `run` is the run that asked for them,
    /// if one did. None, and nothing is handed, if the app would have too
    /// much.
    #[must_use]
    pub fn hand(&self, key: &AppKey, run: Option<u64>, entries: Vec<Entry>) -> Option<Vec<u64>> {
        fn which(entry: &Entry) -> (String, bool, bool, bool) {
            (entry.place.clone(), entry.change, entry.copy, entry.in_place)
        }
        let mut table = self.table();
        let has = table.apps.entry(key.clone()).or_default();
        if has.files.len() + entries.len() > HANDS_MAX {
            return None;
        }
        let known = has.files.iter().map(|(number, entry)| (which(entry), *number));
        let mut known: HashMap<_, u64> = known.collect();
        let numbers: Vec<u64> = entries
            .into_iter()
            .map(|entry| {
                let number = *known.entry(which(&entry)).or_insert_with(|| {
                    has.last += 1;
                    has.last
                });
                has.files.insert(number, entry);
                number
            })
            .collect();
        if let Some(run) = run.and_then(|run| table.runs.get_mut(&run)) {
            run.seen.extend(&numbers);
        }
        drop(table);
        self.changed(key);
        Some(numbers)
    }

    /// Takes that `app` uses the file with this number again, and gives it.
    #[must_use]
    pub fn use_again(&self, app: &App, number: u64, now: Moment) -> Option<Entry> {
        let mut table = self.table();
        let entry = table.apps.get_mut(&app.key)?.files.get_mut(&number)?;
        entry.used = now;
        let entry = entry.clone();
        if let Some(run) = table.runs.get_mut(&app.run) {
            run.seen.insert(number);
        }
        drop(table);
        self.changed(&app.key);
        Some(entry)
    }

    /// Takes that `app` has a descriptor of the file with this number.
    pub fn is_open(&self, app: &App, number: u64) {
        if let Some(run) = self.table().runs.get_mut(&app.run) {
            run.open.insert(number);
        }
    }

    /// Takes an app's file out of its hands, and gives it. A folder that a run
    /// of the app works in stays on the list until that has ended, as the app
    /// has it until then.
    pub fn let_go(&self, key: &AppKey, number: u64) -> Option<Entry> {
        let mut table = self.table();
        let stays = table.is_worked_in(key, number);
        let files = &mut table.apps.get_mut(key)?.files;
        let gone = if stays {
            let entry = files.get_mut(&number)?;
            entry.goes = true;
            entry.clone()
        } else {
            files.remove(&number)?
        };
        drop(table);
        self.changed(key);
        Some(gone)
    }

    /// Takes that the runner of `app` put the folder with this number into its
    /// view. False if the app is not to have it any more: it was taken back
    /// meanwhile.
    #[must_use]
    pub fn works_in(&self, app: &App, number: u64) -> bool {
        let mut table = self.table();
        let Table { apps, runs, .. } = &mut *table;
        let entry = apps.get(&app.key).and_then(|has| has.files.get(&number));
        let is_its = entry.is_some_and(|entry| entry.in_place && !entry.goes);
        if is_its && let Some(run) = runs.get_mut(&app.run) {
            run.works_in.insert(number);
        }
        is_its
    }

    /// The same of the folder at `place`, which was in the view of the run
    /// before this docd. One that only goes with the run is there until then.
    #[must_use]
    pub fn still_works_in(&self, key: &AppKey, run: u64, place: &str) -> bool {
        let mut table = self.table();
        let Table { apps, runs, .. } = &mut *table;
        let mut files = apps.get(key).into_iter().flat_map(|has| &has.files);
        let its = files.find(|(_, entry)| entry.in_place && entry.place == place);
        if let (Some((number, _)), Some(run)) = (its, runs.get_mut(&run)) {
            run.works_in.insert(*number);
        }
        its.is_some()
    }

    /// Takes the files at `places` back from the app with this ID, whoever
    /// published it; all it has if there are none. Gives the folders among them
    /// that it works in at their own paths. One that a run of it has in its view
    /// is out of its reach, and off the list, with [`Hands::is_out_of_reach`].
    pub fn take_back(&self, app: &str, places: &[String]) -> Vec<String> {
        let (mut changed, mut in_place) = (Vec::new(), Vec::new());
        let mut table = self.table();
        let Table { apps, runs, .. } = &mut *table;
        for (key, has) in apps.iter_mut().filter(|(key, _)| key.id == app) {
            let is_worked_in = |number: &u64| {
                runs.values().any(|run| run.key == *key && run.works_in.contains(number))
            };
            let mut is_changed = false;
            has.files.retain(|number, entry| {
                if !places.is_empty() && !places.contains(&entry.place) {
                    return true;
                }
                is_changed = true;
                if entry.in_place {
                    in_place.push(entry.place.clone());
                }
                entry.goes = entry.in_place && is_worked_in(number);
                entry.goes
            });
            changed.extend(is_changed.then(|| key.clone()));
        }
        drop(table);
        changed.iter().for_each(|key| self.changed(key));
        in_place
    }

    /// Takes that no run of the app with this ID has the folders at `places`
    /// any more, which were taken back from it.
    pub fn is_out_of_reach(&self, app: &str, places: &[String]) {
        let mut table = self.table();
        let mut changed = Vec::new();
        for (key, has) in table.apps.iter_mut().filter(|(key, _)| key.id == app) {
            let is_gone = |_: &u64, entry: &mut Entry| entry.goes && places.contains(&entry.place);
            if has.files.extract_if(.., is_gone).count() > 0 {
                changed.push(key.clone());
            }
        }
        drop(table);
        changed.iter().for_each(|key| self.changed(key));
    }

    /// Whether the app with this key can work in the folder at `place` as in
    /// one more, or does already.
    #[must_use]
    pub fn has_room_in_place(&self, key: &AppKey, place: &str) -> bool {
        let table = self.table();
        let files = table.apps.get(key).into_iter().flat_map(|has| has.files.values());
        let mut others = files.filter(|entry| entry.in_place && entry.place != place);
        others.nth(IN_PLACE_MAX - 1).is_none()
    }

    /// Has the request `asker` told once the lists of the app with this ID
    /// are on the disk as they are now, or cannot be.
    pub fn tell_written(&self, app: &str, asker: Asker) {
        let _ = self.changed.send(Changed::TakenBack { app: app.to_owned(), asker });
    }

    /// Where the copies are that apps have.
    #[must_use]
    pub fn copies(&self) -> Vec<String> {
        let table = self.table();
        let files = table.apps.values().flat_map(|has| has.files.values());
        files.filter(|entry| entry.copy).map(|entry| entry.place.clone()).collect()
    }

    /// Takes what goes with a run out of the hands of the apps that did not
    /// outlive the docd before this, and gives the places of the copies among
    /// it. It is asked for once the apps that run have had the time to say so.
    #[must_use]
    pub fn let_go_of_old(&self) -> Vec<String> {
        let mut table = self.table();
        let Table { apps, runs, old } = &mut *table;
        let (mut places, mut changed) = (Vec::new(), BTreeSet::new());
        for (key, number) in std::mem::take(old) {
            if runs.values().any(|run| run.key == key) {
                continue;
            }
            if let Some(gone) = apps.get_mut(&key).and_then(|has| has.files.remove(&number)) {
                places.extend(gone.copy.then_some(gone.place));
                changed.insert(key);
            }
        }
        drop(table);
        changed.iter().for_each(|key| self.changed(key));
        places
    }

    // Moving.

    /// Takes that the file at `place` is about to be moved, once nobody
    /// changes it any more. False if somebody does for too long, or moves it
    /// already. It is on its way until [`Hands::is_moved`].
    #[must_use]
    pub fn begin_move(&self, place: &str) -> bool {
        let until = Instant::now() + WRITES_FOR;
        let mut crossing = self.crossing();
        if !crossing.moving.insert(place.to_owned()) {
            return false;
        }
        while crossing.is_changing(place) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                crossing.moving.remove(place);
                self.crossing.1.notify_all();
                return false;
            }
            let waited = self.crossing.1.wait_timeout(crossing, left);
            crossing = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }

    /// Whether the file at `place` is on its way, or waits to be.
    #[cfg(test)]
    pub(crate) fn is_on_its_way(&self, place: &str) -> bool {
        self.crossing().is_moving(place)
    }

    /// Takes that the file at `place` is on its way no more: it is at `to`,
    /// or where it was if none is said.
    pub fn is_moved(&self, place: &str, to: Option<&str>) {
        let mut crossing = self.crossing();
        crossing.moving.remove(place);
        if let Some(to) = to {
            crossing.last += 1;
            let last = crossing.last;
            crossing.moved.push_back((last, place.to_owned(), to.to_owned()));
            if crossing.moved.len() > MOVED_MAX {
                crossing.moved.pop_front();
            }
        }
        self.crossing.1.notify_all();
    }

    /// Takes that something is changed of what an app has by this number, as
    /// long as what it gives is held.
    ///
    /// # Errors
    ///
    /// EACCES when the app does not have it, and EBUSY while a file of it is
    /// moved.
    pub fn change(&self, key: &AppKey, number: u64) -> io::Result<Changing> {
        let until = Instant::now() + MOVES_FOR;
        let mut crossing = self.crossing();
        loop {
            // It may be elsewhere once it was moved.
            let place = self.entry(key, number).ok_or_else(|| error(libc::EACCES))?.place;
            if !crossing.is_moving(&place) {
                *crossing.changing.entry(place.clone()).or_default() += 1;
                return Ok(Changing { crossing: self.crossing.clone(), place });
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(error(libc::EBUSY));
            }
            let waited = self.crossing.1.wait_timeout(crossing, left);
            crossing = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// The number of the last move.
    #[must_use]
    pub fn last_move(&self) -> u64 {
        self.crossing().last
    }

    /// Where the file went that was at `place` when `since` was the last
    /// move; none if it is there still.
    #[must_use]
    pub fn went_to(&self, place: &str, since: u64) -> Option<String> {
        let crossing = self.crossing();
        let mut at = None;
        for (number, from, to) in &crossing.moved {
            if *number > since && at.unwrap_or(place) == from {
                at = Some(to.as_str());
            }
        }
        at.map(str::to_owned)
    }

    /// Takes that the file at `from` is at `to`, where the app with this key
    /// moved it: its numbers go along.
    pub fn follow(&self, key: &AppKey, from: &str, to: &str) {
        let folder = |path| split(path).map(|(folder, _)| folder);
        let mut table = self.table();
        let Some(has) = table.apps.get_mut(key) else { return };
        for entry in has.files.values_mut().filter(|entry| entry.place == from && !entry.folder) {
            to.clone_into(&mut entry.place);
            if folder(from) != folder(to) {
                // What went along with it did not go along.
                entry.along.clear();
            }
        }
        drop(table);
        self.changed(key);
    }

    // Looking.

    /// The file an app has by this number.
    #[must_use]
    pub fn entry(&self, key: &AppKey, number: u64) -> Option<Entry> {
        self.table().apps.get(key)?.files.get(&number).cloned()
    }

    /// Whether the app with this key has the person's file or folder at
    /// `place`, and may change it if it is to `change`.
    #[must_use]
    pub fn has(&self, key: &AppKey, place: &str, change: bool) -> bool {
        self.has_one(key, |entry| entry.has(place, change))
    }

    /// Whether the app with this key has a file or folder of the person's
    /// that is so.
    #[must_use]
    pub fn has_one(&self, key: &AppKey, is_so: impl Fn(&Entry) -> bool) -> bool {
        let table = self.table();
        let mut files = table.apps.get(key).into_iter().flat_map(|has| has.files.values());
        files.any(|entry| !entry.copy && is_so(entry))
    }

    /// Whether the app with this key would have what is put at `place`, or
    /// something in it. The files that it has need not be there: what counts
    /// is the place.
    #[must_use]
    pub fn would_have(&self, key: &AppKey, place: &str) -> bool {
        self.has_one(key, |entry| entry.would_have(place))
    }

    /// The file an app names by the path at which it finds it. What is in a
    /// folder that it works in counts once its runner put that into its view,
    /// and so looked at what is in there by now.
    #[must_use]
    pub fn find(&self, key: &AppKey, path: &str) -> Option<Found> {
        self.find_by(key, path, |table, number, _| table.is_worked_in(key, number))
    }

    /// The same, or what an app asks for so that it finds it there: a folder on
    /// its list that it does not work in yet, or a file in one.
    #[must_use]
    pub fn find_listed(&self, key: &AppKey, path: &str) -> Option<Found> {
        self.find_by(key, path, |_, _, entry| !entry.goes)
    }

    /// The file at `path`, among the folders in place only in one that `is_so`.
    fn find_by(
        &self,
        key: &AppKey,
        path: &str,
        is_so: impl Fn(&Table, u64, &Entry) -> bool,
    ) -> Option<Found> {
        if !is_plain(path) {
            return None;
        }
        if let Some(found) = self.find_in_place(key, path, is_so) {
            return Some(found);
        }
        let mut parts = path.strip_prefix(DOCUMENTS)?.strip_prefix('/')?.splitn(3, '/');
        let number = number(parts.next()?)?;
        let entry = self.entry(key, number).filter(|entry| !entry.in_place)?;
        let entry = entry.of(parts.next()?)?;
        let beneath = parts.next().unwrap_or_default();
        let is_it = beneath.is_empty() || entry.folder;
        is_it.then(|| Found { number, entry, beneath: beneath.to_owned() })
    }

    /// The folder that the app works in at its own path, that `is_so`, and that
    /// the one at `path` is or is in: the innermost one.
    fn find_in_place(
        &self,
        key: &AppKey,
        path: &str,
        is_so: impl Fn(&Table, u64, &Entry) -> bool,
    ) -> Option<Found> {
        let table = self.table();
        let files = table.apps.get(key)?.files.iter();
        let holding = files.filter(|(number, entry)| {
            entry.in_place && is_in(path, &entry.place) && is_so(&table, **number, entry)
        });
        let (number, entry) = holding.max_by_key(|(_, entry)| entry.place.len())?;
        let beneath = path[entry.place.len()..].trim_start_matches('/').to_owned();
        Some(Found { number: *number, entry: entry.clone(), beneath })
    }

    /// What the app with this key has, or every app, the last used first.
    /// Copies are not in it: they are the app's own business.
    #[must_use]
    pub fn held(&self, of: impl Fn(&AppKey) -> bool) -> Vec<apps::Held> {
        self.rows(|key, _| of(key))
    }

    /// What the app with this key is told that it has, in the same order: none
    /// of what it gave back, which the person still sees.
    #[must_use]
    pub fn held_by(&self, app: &AppKey) -> Vec<apps::Held> {
        self.rows(|key, entry| key == app && !entry.goes)
    }

    fn rows(&self, is_one: impl Fn(&AppKey, &Entry) -> bool) -> Vec<apps::Held> {
        let table = self.table();
        let is_open = |key: &AppKey, number: &u64| {
            let has = |run: &Run| run.open.contains(number) || run.works_in.contains(number);
            table.runs.values().any(|run| run.key == *key && has(run))
        };
        let all = table.apps.iter();
        let mut held: Vec<apps::Held> = all
            .flat_map(|(key, has)| {
                has.files.iter().map(move |(number, entry)| (key, number, entry))
            })
            .filter(|(key, _, entry)| !entry.copy && is_one(key, entry))
            .map(|(key, number, entry)| apps::Held {
                app: key.id.clone(),
                path: entry.path(*number),
                place: entry.place.clone(),
                folder: entry.folder,
                change: entry.change,
                used: entry.used,
                open: is_open(key, number),
                in_place: entry.in_place,
            })
            .collect();
        held.sort_by(|a, b| b.used.cmp(&a.used).then_with(|| a.place.cmp(&b.place)));
        held
    }

    /// The folder that an app's last chooser was left in.
    #[must_use]
    pub fn chose_in(&self, key: &AppKey) -> Option<String> {
        self.table().apps.get(key)?.chose_in.clone()
    }

    /// Takes that an app's chooser was left in `folder`.
    pub fn set_chose_in(&self, key: &AppKey, folder: &str) {
        self.table().apps.entry(key.clone()).or_default().chose_in = Some(folder.to_owned());
        self.changed(key);
    }

    // Runs.

    /// Takes that `app` runs from now on.
    pub fn begins(&self, app: &App) {
        let (seen, open, works_in) = <_>::default();
        self.table().runs.insert(app.run, Run { key: app.key.clone(), seen, open, works_in });
    }

    /// Takes that it ended: its copies are out of its hands, which it gives
    /// the places of, and so are the folders that only it still worked in, and
    /// what it did not use for the longest time if it has more than an app
    /// keeps.
    pub fn ended(&self, run: u64) -> Vec<String> {
        let mut table = self.table();
        let Some(Run { key, .. }) = table.runs.remove(&run) else { return Vec::new() };
        if table.runs.values().any(|other| other.key == key) {
            return Vec::new();
        }
        let Some(has) = table.apps.get_mut(&key) else { return Vec::new() };
        let copies = has.files.extract_if(.., |_, entry| entry.copy);
        let copies: Vec<String> = copies.map(|(_, entry)| entry.place).collect();
        let folders = has.files.extract_if(.., |_, entry| entry.goes).count();
        let too_many = has.files.len().saturating_sub(KEPT_MAX);
        let mut by_use: Vec<(Moment, u64)> =
            has.files.iter().map(|(number, entry)| (entry.used, *number)).collect();
        by_use.sort_unstable();
        for (_, number) in &by_use[..too_many] {
            has.files.remove(number);
        }
        drop(table);
        if too_many > 0 || folders > 0 || !copies.is_empty() {
            self.changed(&key);
        }
        copies
    }

    /// The numbers that a run saw and its app still has.
    #[must_use]
    pub fn seen(&self, run: u64) -> Vec<u64> {
        let table = self.table();
        let Some(run) = table.runs.get(&run) else { return Vec::new() };
        let Some(has) = table.apps.get(&run.key) else { return Vec::new() };
        let is_there = |number: &u64| has.files.get(number).is_some_and(|entry| !entry.in_place);
        run.seen.iter().copied().filter(is_there).collect()
    }

    /// Takes that a run looked for this number: it is in its list from now
    /// on if its app has it.
    pub fn sees(&self, run: u64, number: u64) -> Option<Entry> {
        let mut table = self.table();
        let Table { apps, runs, .. } = &mut *table;
        let run = runs.get_mut(&run)?;
        let entry = apps.get(&run.key)?.files.get(&number).filter(|entry| !entry.in_place)?;
        run.seen.insert(number);
        Some(entry.clone())
    }
}

/// The number `text` is, written the one way that docd writes it.
#[must_use]
pub fn number(text: &str) -> Option<u64> {
    let number: u64 = text.parse().ok()?;
    (number > 0 && number.to_string() == text).then_some(number)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::mpsc::{Receiver, channel};

    use file_work::plan::Moment;

    use super::{Entry, Hands, KEPT_MAX, number};
    use crate::kept::Changed;
    use crate::who::{App, AppKey};

    fn app(id: &str, run: u64) -> App {
        App {
            key: AppKey { id: id.into(), key: "k".into() },
            run,
            network: false,
            git_settings: false,
            in_place: false,
        }
    }

    fn file(place: &str, change: bool, used: i64) -> Entry {
        let place = place.to_owned();
        Entry {
            place,
            folder: false,
            change,
            along: Vec::new(),
            used: Moment(used, 0),
            copy: false,
            in_place: false,
            goes: false,
        }
    }

    /// Hands one file, and gives its number.
    fn hand(hands: &Hands, app: &App, entry: Entry) -> u64 {
        hands.hand(&app.key, Some(app.run), vec![entry]).expect("room")[0]
    }

    fn hands() -> (Hands, Receiver<Changed>) {
        let (changed, hears) = channel();
        (Hands::new(BTreeMap::new(), changed), hears)
    }

    /// Who is told that a folder is taken back has it off the list on the disk
    /// as well.
    #[test]
    fn a_folder_that_no_run_has_any_more_is_written_off_the_list() {
        let (hands, hears) = hands();
        let one = app("org.one", 71);
        hands.begins(&one);
        let folder = Entry { folder: true, in_place: true, ..file("/home/work", true, 1) };
        let number = hand(&hands, &one, folder);
        assert!(hands.works_in(&one, number));
        assert_eq!(hands.take_back("org.one", &[]), ["/home/work"]);
        let _ = hears.try_iter().count();
        for (place, is_written) in [("/home/other", false), ("/home/work", true)] {
            hands.is_out_of_reach("org.one", &[place.into()]);
            assert_eq!(hears.try_iter().count() > 0, is_written, "{place}");
            assert_eq!(hands.to_write(&one.key).unwrap().files.is_empty(), is_written, "{place}");
        }
    }

    #[test]
    fn a_number_is_one_apps_alone_and_never_another_files() {
        let (hands, _hears) = hands();
        let (one, two) = (app("org.one", 1), app("org.two", 2));
        assert_eq!(hand(&hands, &one, file("/home/a.txt", true, 1)), 1);
        assert_eq!(hand(&hands, &one, file("/home/b.txt", true, 1)), 2);
        // The same file is the same number; to read it alone is another right.
        assert_eq!(hand(&hands, &one, file("/home/a.txt", true, 5)), 1);
        assert_eq!(hand(&hands, &one, file("/home/a.txt", false, 5)), 3);
        assert_eq!(hands.entry(&two.key, 1), None);
        assert_eq!(hand(&hands, &two, file("/home/c.txt", true, 1)), 1);
        // The same ID by another publisher is another app.
        let other = AppKey { key: "other".into(), ..one.key.clone() };
        assert_eq!(hands.entry(&other, 1), None);
        hands.let_go(&one.key, 3);
        assert_eq!(hand(&hands, &one, file("/home/d.txt", true, 6)), 4);
    }

    #[test]
    fn what_is_put_somewhere_would_be_in_an_app_s_hands() {
        let (hands, _hears) = hands();
        let one = app("org.one", 1);
        let would = |place: &str| hands.would_have(&one.key, place);
        assert!(!would("/home/a.txt"));
        let along = vec!["film.srt".to_owned()];
        hand(&hands, &one, file("/home/deep/in/a (2).txt", false, 1));
        hand(&hands, &one, Entry { along, ..file("/home/film.mp4", false, 1) });
        hand(&hands, &one, Entry { folder: true, ..file("/home/photos", true, 1) });
        hand(&hands, &one, Entry { copy: true, ..file("/copies/b.txt", true, 1) });
        for place in [
            // What it has, and what goes along with that.
            "/home/deep/in/a (2).txt",
            "/home/film.mp4",
            "/home/film.srt",
            "/home/photos",
            "/home/photos/new/x.txt",
            // A folder that would hold it.
            "/home/deep",
            "/home/deep/in",
            // What gets another name where its own is taken or refused.
            "/home/deep/in/a.txt",
            "/home/deep/in/a (7).txt",
            "/home/deep (3)",
            "/home/film (2).srt",
            "/home/photos (2)",
            // What a drive that knows no capital letters takes for it.
            "/home/deep/in/A.TXT",
            "/HOME/Photos/x.txt",
        ] {
            assert!(would(place), "{place}");
        }
        for place in [
            "/home/deep/a.txt",
            "/home/deep/in/b.txt",
            "/home/deep/in/a.txt.zip",
            "/home/dee",
            "/home/photos.zip",
            "/home/film.txt",
            "/copies/b.txt",
            "/users",
        ] {
            assert!(!would(place), "{place}");
        }
        assert!(!hands.would_have(&app("org.two", 2).key, "/home/film.mp4"));
    }

    #[test]
    fn a_name_that_a_drive_changes_is_told_too() {
        let (hands, _hears) = hands();
        let one = app("org.one", 1);
        let long = "é".repeat(118);
        let cut = file_work::names::next(&format!("{}.txt", "é".repeat(125)), false);
        for name in ["who_.txt", "CON_.txt", &format!("{long} (2).txt"), &cut] {
            hand(&hands, &one, file(&format!("/stick/{name}"), true, 1));
        }
        let long = format!("{}.txt", "é".repeat(125));
        for name in ["who?.txt", "con.txt", &long] {
            assert!(hands.would_have(&one.key, &format!("/stick/{name}")), "{name}");
        }
    }

    #[test]
    fn an_app_names_a_file_only_as_it_finds_it() {
        let (hands, _hears) = hands();
        let one = app("org.one", 1);
        let folder = Entry { folder: true, ..file("/home/photos", true, 1) };
        assert_eq!(hand(&hands, &one, file("/home/a.txt", true, 1)), 1);
        assert_eq!(hand(&hands, &one, folder), 2);
        let place = |path: &str| hands.find(&one.key, path).map(|found| found.place());
        assert_eq!(place("/documents/1/a.txt").as_deref(), Some("/home/a.txt"));
        assert_eq!(place("/documents/2/photos").as_deref(), Some("/home/photos"));
        assert_eq!(place("/documents/2/photos/x/1.png").as_deref(), Some("/home/photos/x/1.png"));
        for path in [
            "/home/a.txt",
            "/documents",
            "/documents/1",
            "/documents/1/b.txt",
            "/documents/1/a.txt/x",
            "/documents/01/a.txt",
            "/documents/+1/a.txt",
            "/documents/3/a.txt",
            "/documents/2/photos/../../a.txt",
            "/documents/2/photos//x",
            "/documents/2/photos/",
            "/documents2/a.txt",
            "documents/1/a.txt",
        ] {
            assert_eq!(place(path), None, "{path}");
        }
        assert_eq!((number("0"), number("18446744073709551616")), (None, None));
    }

    #[test]
    fn what_is_taken_back_is_gone_at_once() {
        let (hands, hears) = hands();
        let one = app("org.one", 1);
        hands.begins(&one);
        for (place, change) in [("/home/a.txt", true), ("/home/a.txt", false), ("/home/b", true)] {
            hand(&hands, &one, file(place, change, 1));
        }
        assert_eq!(hands.seen(1), [1, 2, 3]);
        hands.is_open(&one, 3);
        let held = hands.held(|key| key.id == "org.one");
        assert_eq!(held.iter().map(|held| held.open).collect::<Vec<_>>(), [false, false, true]);
        let _ = hears.try_iter().count();
        // Both rights to the one file go.
        hands.take_back("org.one", &["/home/a.txt".into()]);
        assert_eq!((hands.seen(1), hears.try_iter().count()), (vec![3], 1));
        assert_eq!(hands.find(&one.key, "/documents/1/a.txt"), None);
        hands.take_back("org.one", &[]);
        assert_eq!((hands.seen(1), hands.held(|_| true)), (vec![], vec![]));
    }

    #[test]
    fn an_app_that_comes_back_sees_what_it_asks_for() {
        let (hands, _hears) = hands();
        let one = app("org.one", 1);
        hands.begins(&one);
        hand(&hands, &one, file("/home/a.txt", true, 1));
        assert!(hands.ended(1).is_empty());
        let again = app("org.one", 2);
        hands.begins(&again);
        assert!(hands.seen(2).is_empty());
        assert_eq!(hands.sees(2, 1).unwrap().place, "/home/a.txt");
        assert_eq!((hands.seen(2), hands.sees(2, 2)), (vec![1], None));
        assert_eq!(hands.use_again(&again, 1, Moment(9, 0)).unwrap().used, Moment(9, 0));
        assert_eq!(hands.sees(7, 1), None, "a run nobody began");
    }

    #[test]
    fn a_file_that_its_app_moves_keeps_its_number() {
        let (hands, hears) = hands();
        let (one, two) = (app("org.one", 1), app("org.two", 2));
        let with = Entry { along: vec!["a.srt".into()], ..file("/home/a.txt", true, 1) };
        assert_eq!(hand(&hands, &one, with), 1);
        assert_eq!(hand(&hands, &two, file("/home/a.txt", true, 1)), 1);
        let since = hands.last_move();
        assert!(hands.begin_move("/home/a.txt"));
        assert!(!hands.begin_move("/home/a.txt"), "it is on its way");
        let _ = hears.try_iter().count();
        hands.follow(&one.key, "/home/a.txt", "/home/b.txt");
        hands.is_moved("/home/a.txt", Some("/home/b.txt"));
        assert_eq!(hears.try_iter().count(), 1);
        let entry = hands.entry(&one.key, 1).unwrap();
        assert_eq!((entry.path(1), entry.along.len()), ("/documents/1/b.txt".into(), 1));
        // Another app was let in where the file was.
        assert_eq!(hands.entry(&two.key, 1).unwrap().place, "/home/a.txt");
        assert!(hands.begin_move("/home/b.txt"));
        hands.follow(&one.key, "/home/b.txt", "/home/x/b.txt");
        hands.is_moved("/home/b.txt", Some("/home/x/b.txt"));
        assert!(hands.entry(&one.key, 1).unwrap().along.is_empty());
        // Who had it open before the first move finds it, and who opened
        // another one of the old name after that has that one.
        assert_eq!(hands.went_to("/home/a.txt", since).as_deref(), Some("/home/x/b.txt"));
        assert_eq!(hands.went_to("/home/a.txt", since + 1), None);
        assert_eq!(hands.went_to("/home/b.txt", since + 1).as_deref(), Some("/home/x/b.txt"));
    }

    #[test]
    fn a_change_and_a_move_do_not_cross() {
        let (hands, _hears) = hands();
        let one = app("org.one", 1);
        let folder = Entry { folder: true, ..file("/home/work", true, 1) };
        assert_eq!(hand(&hands, &one, file("/home/a.txt", true, 1)), 1);
        assert_eq!(hand(&hands, &one, folder), 2);
        assert!(hands.change(&one.key, 7).is_err());
        let changing = hands.change(&one.key, 1).unwrap();
        // What is changed elsewhere holds up nobody.
        assert!(hands.begin_move("/home/work/b.txt"));
        let busy = hands.change(&one.key, 2).map(drop).unwrap_err();
        assert_eq!(busy.raw_os_error(), Some(libc::EBUSY));
        hands.is_moved("/home/work/b.txt", None);
        assert!(hands.change(&one.key, 2).is_ok());
        std::thread::scope(|threads| {
            let moves = threads.spawn(|| hands.begin_move("/home/a.txt"));
            while hands.crossing().moving.is_empty() {
                std::thread::yield_now();
            }
            assert!(!moves.is_finished());
            drop(changing);
            assert!(moves.join().unwrap());
            // A save that comes meanwhile is one of the file where it is
            // then.
            let saves = threads.spawn(|| hands.change(&one.key, 1).map(|now| now.place.clone()));
            hands.follow(&one.key, "/home/a.txt", "/home/c.txt");
            hands.is_moved("/home/a.txt", Some("/home/c.txt"));
            assert_eq!(saves.join().unwrap().unwrap(), "/home/c.txt");
        });
    }

    #[test]
    fn copies_go_with_the_last_run_and_no_list_grows_for_ever() {
        let (hands, _hears) = hands();
        let one = app("org.one", 1);
        hands.begins(&one);
        hands.begins(&app("org.one", 2));
        hand(&hands, &one, Entry { copy: true, ..file("/store/x", true, 1) });
        for number in 0..KEPT_MAX as i64 + 5 {
            hand(&hands, &one, file(&format!("/home/{number}"), true, number));
        }
        assert!(hands.held(|_| true).iter().all(|held| held.place != "/store/x"));
        // An app outlives a docd that dies, and has its copies open.
        assert!(hands.to_write(&one.key).unwrap().files.values().any(|entry| entry.copy));
        assert!(hands.ended(1).is_empty(), "another run has the copy");
        assert_eq!(hands.ended(2), ["/store/x"]);
        let held = hands.held(|_| true);
        assert_eq!((held.len(), held[0].place.as_str()), (KEPT_MAX, "/home/1004"));
        assert!(held.iter().all(|held| held.place != "/home/4"));
    }
}
