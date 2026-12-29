// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Earlier versions of documents (ADR 1250): copies that docd makes when an
//! app asks for that, on the drive the document is on.
//!
//! - [`place`] says in which folder those of a file are: the rule is that of
//!   the Trash.
//! - [`store`] keeps them there, so that neither a crash nor a full drive nor
//!   one that is pulled out costs a version that was promised.
//! - [`thin`] says which stay, reckoned from their ages and sizes alone.
//!
//! [`Versions`] is all of it for the rest of docd. What it is told of files
//! that docd itself moves or deletes ([`Follow`]) it does on threads of its
//! own, in the order in which it was told, a drive that does not answer apart
//! from the others.

pub mod disk;
pub mod index;
pub mod place;
pub mod store;
pub mod strand;
pub mod thin;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use file_job::files::{Files, Held, reach};
use file_job::system::System;
use file_job::why::why;
use file_work::apps::Refused;
use file_work::plan::{Moment, Person, Step};
use file_work::said::Why;
use file_work::versions::{AppUse, Kept, NoVersions, VersionsUse};
use file_work::{split, trash};
use serde::{Deserialize, Serialize};
use settings_file::documents::{self, Documents};

use self::disk::{Direct, Disk};
use self::index::{Identity, Row};
use self::place::{Drives, Finds, Place};
use self::store::{Asks, Named, Others, Store, identity};
use self::strand::Strand;
use crate::documents::open_file;
use crate::kept;
use crate::report::report;
use crate::sharing::DRIVES;
use crate::trash::is_clock_set;

/// For how long an app has to be gone until its versions go, in seconds: as
/// long as the Trash keeps a file as built. A person who installs it again
/// finds them, and so does one whose app was only stopped, or is being built.
const GONE_FOR: i64 = 30 * 24 * 60 * 60;

/// What docd did itself with files that may have versions.
#[derive(Debug, PartialEq, Eq)]
pub enum Follow {
    /// The job begins, and deletes this for good; all that is in the Trash if
    /// it is none.
    Goes {
        /// Its number.
        job: u64,
        /// The paths.
        paths: Option<Vec<String>>,
    },
    /// It ended.
    Went {
        /// Its number.
        job: u64,
    },
    /// This was moved.
    Did(Vec<Moved>),
}

/// Something that has another path now, with all that is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    /// Where it was.
    pub from: String,
    /// Where it is.
    pub to: String,
    /// Whether the same was there before.
    pub joins: bool,
}

impl Moved {
    /// What `step` moved, if it did.
    #[must_use]
    pub fn by(step: &Step) -> Option<Moved> {
        let (from, to, joins) = match step {
            Step::Moved { from, to, .. } => (from, to, false),
            Step::Found { from, to, .. } => (from, to, true),
            Step::Trashed { from, at, .. } => (from, at, false),
            Step::Back { at, path, .. } if !at.is_empty() => (at, path, false),
            _ => return None,
        };
        Some(Moved { from: from.clone(), to: to.clone(), joins })
    }
}

/// The versions of a person's files.
#[derive(Clone)]
pub struct Versions(Arc<Inner>);

struct Inner {
    finds: Box<dyn Finds>,
    disk: Arc<dyn Disk>,
    /// The system's settings of documents, and the person's own.
    settings: (PathBuf, PathBuf),
    /// What timed(8) says of itself.
    clock: PathBuf,
    /// The file with what is known of apps that are gone.
    known: PathBuf,
    /// The time on the wall.
    now: fn() -> Moment,
    /// The stores that were looked at, by where they are.
    stores: Mutex<HashMap<String, Arc<Store>>>,
    /// What is done in turn: for each store, and before that to find out
    /// which ones it is about.
    strands: Mutex<HashMap<String, Strand>>,
    first: Strand,
}

/// What versions are made with.
pub struct Given {
    /// Says where they are.
    pub finds: Box<dyn Finds>,
    /// Does what is done to the disk.
    pub disk: Arc<dyn Disk>,
    /// The system's settings of documents, and the person's own.
    pub settings: (PathBuf, PathBuf),
    /// What timed(8) says of itself.
    pub clock: PathBuf,
    /// The file with what is known of apps that are gone.
    pub known: PathBuf,
    /// The time on the wall.
    pub now: fn() -> Moment,
}

impl Given {
    /// What there is on this computer for `person`, whose docd keeps what it
    /// knows in the folder `state`.
    #[must_use]
    pub fn of(
        person: Person,
        state: &std::path::Path,
        clock: PathBuf,
        now: fn() -> Moment,
    ) -> Given {
        let own = PathBuf::from(&person.home).join(documents::PERSONAL);
        Given {
            finds: Box::new(Drives { person }),
            disk: Arc::new(Direct),
            settings: (documents::SYSTEM.into(), own),
            clock,
            known: state.join("versions.json"),
            now,
        }
    }
}

/// What is known of the apps that have versions.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    /// Each app that was installed when docd looked, and since when it is no
    /// longer. One that never was is a program of the system.
    apps: BTreeMap<String, Option<i64>>,
}

/// A file, as it is now.
struct Now {
    file: fs::File,
    size: u64,
    identity: Option<Identity>,
    /// The path of its folder.
    folder: String,
}

impl Now {
    /// The file at `path`, which has no link on the way.
    fn at(path: &str) -> io::Result<Now> {
        let (above, name) = split(path).ok_or(io::ErrorKind::InvalidInput)?;
        let folder = reach(&System, above)?;
        let file = open_file(&folder, name, false)?;
        let facts = System.facts_of(Held::File(&file))?;
        // By its name, which may be another file's in this moment.
        let identity = identity(&folder, name)?.filter(|one| one.number == facts.seen.ino);
        Ok(Now { file, size: facts.seen.size, identity, folder: above.to_owned() })
    }
}

fn failed(error: &io::Error) -> Refused {
    Refused::Failed(why(error))
}

/// Reports `why` the versions in `store` cannot be read. That they are too many
/// it said itself, once.
fn says(store: &Store, why: &io::Error) {
    if why.kind() != io::ErrorKind::FileTooLarge {
        report(&format!("{}: {why}", store.place.store));
    }
}

fn not_kept(error: &io::Error) -> Refused {
    Refused::NotKept(NoVersions::Drive(why(error)))
}

impl Versions {
    /// Those of a person, with what is `given`.
    #[must_use]
    pub fn new(given: Given) -> Versions {
        let Given { finds, disk, settings, clock, known, now } = given;
        Versions(Arc::new(Inner {
            finds,
            disk,
            settings,
            clock,
            known,
            now,
            stores: Mutex::default(),
            strands: Mutex::default(),
            first: Strand::default(),
        }))
    }

    // What apps ask.

    /// Keeps the file at `path` as it is now, for `app`. It is on the disk
    /// once this returns. Whether the one who asks is `confined` decides, here
    /// as below, what counts as this file's ([`Named::by_content`]).
    ///
    /// # Errors
    ///
    /// Why it is not kept.
    pub fn keep(
        &self,
        path: &str,
        app: &str,
        why: Kept,
        left_out: Option<&fs::File>,
        confined: bool,
    ) -> Result<(), Refused> {
        let inner = &self.0;
        let versions = inner.settings().versions;
        if !versions.keep {
            return Err(Refused::NotKept(NoVersions::Off));
        }
        let now = Now::at(path).map_err(|e| failed(&e))?;
        let place = inner.finds.of(&now.folder, true).map_err(|e| not_kept(&e))?;
        let name = place.name_of(path).ok_or(Refused::Failed(Why::Missing))?;
        let named = Named { name: &name, identity: now.identity, by_content: !confined };
        let asks = Asks {
            app,
            why,
            now: (inner.now)(),
            is_set: inner.is_set(),
            percent: versions.percent,
            is_apart: left_out.is_some(),
        };
        inner.store(place).keep(named, left_out.unwrap_or(&now.file), &asks)
    }

    /// The versions of the file at `path`, the last one first, and why there
    /// will be no more, if so.
    ///
    /// # Errors
    ///
    /// Why they cannot be listed.
    pub fn list(
        &self,
        path: &str,
        confined: bool,
    ) -> Result<(Vec<Row>, Option<NoVersions>), Refused> {
        let inner = &self.0;
        let now = Now::at(path).map_err(|e| failed(&e))?;
        let place = match inner.finds.of(&now.folder, false) {
            Ok(place) => place,
            Err(e) => return Ok((Vec::new(), Some(NoVersions::Drive(why(&e))))),
        };
        let name = place.name_of(path).ok_or(Refused::Failed(Why::Missing))?;
        let store = inner.store(place);
        let named = Named { name: &name, identity: now.identity, by_content: !confined };
        let rows = store.list(named);
        let rows = rows.map_err(|e| failed(&e))?;
        let versions = inner.settings().versions;
        let none = if versions.keep {
            store.refuses(now.size, versions.percent)
        } else {
            Some(NoVersions::Off)
        };
        Ok((rows, none))
    }

    /// The version `id` of the file at `path`, and its content, to be read.
    ///
    /// # Errors
    ///
    /// Why it cannot be.
    pub fn open(&self, path: &str, id: &str, confined: bool) -> Result<(Row, fs::File), Refused> {
        let missing = || Refused::Failed(Why::Missing);
        let number = id.parse().map_err(|_| missing())?;
        let now = Now::at(path).map_err(|e| failed(&e))?;
        let place = self.0.finds.of(&now.folder, false).map_err(|e| failed(&e))?;
        let name = place.name_of(path).ok_or_else(missing)?;
        let named = Named { name: &name, identity: now.identity, by_content: !confined };
        self.0.store(place).open(named, number).map_err(|e| failed(&e))
    }

    /// What the person chose for documents.
    #[must_use]
    pub fn settings(&self) -> Documents {
        self.0.settings()
    }

    // What Settings asks.

    /// The room that versions take on the drives that are here and can be
    /// read.
    ///
    /// # Errors
    ///
    /// When none can.
    pub fn used(&self) -> io::Result<VersionsUse> {
        let inner = &self.0;
        let mut all: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        let (mut are_read, mut failed) = (false, None);
        for store in inner.all() {
            let used = match store.used() {
                Ok(used) => used,
                Err(why) => {
                    says(&store, &why);
                    failed = Some(why);
                    continue;
                }
            };
            are_read = true;
            for (app, (bytes, count)) in used {
                let (all_bytes, all_count) = all.entry(app).or_default();
                *all_bytes = all_bytes.saturating_add(bytes);
                *all_count += count;
            }
        }
        if let Some(why) = failed.filter(|_| !are_read) {
            return Err(why);
        }
        let bytes = all.values().fold(0, |all: u64, (bytes, _)| all.saturating_add(*bytes));
        let mut apps: Vec<AppUse> =
            all.into_iter().map(|(app, (bytes, count))| AppUse { app, bytes, count }).collect();
        apps.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.app.cmp(&b.app)));
        Ok(VersionsUse { apps, bytes, most: inner.most() })
    }

    /// Removes all versions that count for `app` on the drives that are here
    /// ([`Keeper::app`](file_work::versions::Keeper::app)).
    ///
    /// # Errors
    ///
    /// When a store cannot be read. Those of the others are gone.
    pub fn clear(&self, app: &str) -> io::Result<()> {
        let mut cleared = Ok(());
        for store in self.0.all() {
            cleared = cleared.and(store.clear(app));
        }
        cleared
    }

    // What docd did with files.

    /// Has the versions follow what was done, on threads of their own.
    pub fn follow(&self, follow: Follow) {
        self.follow_and(follow, ());
    }

    /// Has the versions follow what was `moved`, and returns once they did.
    pub fn follows(&self, moved: Vec<Moved>) {
        if moved.is_empty() {
            return;
        }
        // It waits for what was done before.
        let (done, is_done) = channel::<()>();
        self.follow_and(Follow::Did(moved), done);
        let _ = is_done.recv();
    }

    /// Has the versions follow what was done, and lets go of `until` then.
    fn follow_and<T: Clone + Send + 'static>(&self, follow: Follow, until: T) {
        let (inner, follow) = (self.0.clone(), Arc::new(follow));
        self.0.first.run(move || {
            for store in inner.stores_for(&follow) {
                let (inner_, follow, until) = (inner.clone(), follow.clone(), until.clone());
                let key = store.place.store.clone();
                inner.strand(key).run(move || {
                    inner_.follows(&store, &follow);
                    drop(until);
                });
            }
        });
    }

    /// Waits until all that was done before was followed, but no longer than
    /// `within`. False if that was not enough.
    pub fn rest(&self, within: Duration) -> bool {
        let (done, is_done) = channel::<()>();
        // It comes last in each line.
        self.follow_and(Follow::Did(Vec::new()), done);
        is_done.recv_timeout(within) == Err(RecvTimeoutError::Disconnected)
    }

    /// Looks through all versions: which go by their age, and those of apps
    /// that are gone. `installed` are the IDs of the apps there are, if that
    /// is known.
    pub fn look(&self, installed: Option<&HashSet<String>>) {
        let inner = &self.0;
        let now = inner.is_set().then(|| (inner.now)().0);
        let percent = inner.settings().versions.percent;
        for store in inner.all() {
            if let Err(why) = store.look(now, percent) {
                says(&store, &why);
            }
        }
        if let (Some(installed), Some(now)) = (installed, now)
            && let Err(why) = self.look_at_apps(installed, now)
        {
            report(&format!("the versions of apps that are gone stay: {why}"));
        }
    }

    /// Removes the versions of the apps that were installed once and are gone
    /// for [`GONE_FOR`].
    fn look_at_apps(&self, installed: &HashSet<String>, now: i64) -> io::Result<()> {
        let inner = &self.0;
        let mut known = Known::default();
        if let Ok(text) = fs::read(&inner.known) {
            // Then nobody knows which of those that are gone were an app's and
            // not a program's of the system. They stay until the person clears
            // them.
            known = serde_json::from_slice(&text).unwrap_or_else(|why| {
                report(&format!("{}: {why}", inner.known.display()));
                Known::default()
            });
        }
        let mut gone = Vec::new();
        for app in self.used()?.apps.into_iter().map(|used| used.app) {
            if installed.contains(&app) {
                known.apps.insert(app, None);
            } else if let Some(since) = known.apps.get_mut(&app) {
                // A moment that is still to come was said by a clock that
                // was wrong then.
                let first = since.map_or(now, |since| since.min(now));
                *since = Some(first);
                if now - first >= GONE_FOR {
                    gone.push(app);
                }
            }
        }
        for app in gone {
            self.clear(&app)?;
            known.apps.remove(&app);
        }
        kept::write(&inner.known, &known)
    }
}

impl std::fmt::Debug for Versions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Versions")
    }
}

impl Inner {
    fn settings(&self) -> Documents {
        // The programs that show the settings say what is wrong in them.
        let (system, own) = &self.settings;
        Documents::read(system, Some(own)).0
    }

    /// Whether the clock can be trusted.
    fn is_set(&self) -> bool {
        is_clock_set(&fs::read_to_string(&self.clock).unwrap_or_default())
    }

    fn store(&self, place: Place) -> Arc<Store> {
        let mut stores = self.stores.lock().unwrap_or_else(PoisonError::into_inner);
        let known = stores.get(&place.store).filter(|store| store.place == place);
        if let Some(store) = known {
            return store.clone();
        }
        let store = Arc::new(Store::new(place.clone(), self.disk.clone()));
        stores.insert(place.store, store.clone());
        store
    }

    /// The stores that are there, and those that were looked at before.
    fn all(&self) -> Vec<Arc<Store>> {
        let mut all: Vec<Arc<Store>> =
            self.finds.all().into_iter().map(|place| self.store(place)).collect();
        let known = self.stores.lock().unwrap_or_else(PoisonError::into_inner);
        let more = known
            .values()
            .filter(|store| all.iter().all(|other| other.place.store != store.place.store));
        let more: Vec<Arc<Store>> = more.cloned().collect();
        drop(known);
        all.extend(more);
        all
    }

    /// The most bytes that the versions of one app may take on the drive of
    /// the home.
    fn most(&self) -> u64 {
        let home = self.finds.home();
        let room = reach(&System, &home).ok().and_then(|home| self.disk.room(&home));
        let percent = u64::from(self.settings().versions.percent);
        room.map_or(u64::MAX, |room| room.all / 100 * percent)
    }

    fn strand(&self, store: String) -> Strand {
        let mut strands = self.strands.lock().unwrap_or_else(PoisonError::into_inner);
        strands.entry(store).or_default().clone()
    }

    /// The stores that `follow` may be about.
    fn stores_for(&self, follow: &Follow) -> Vec<Arc<Store>> {
        let mut stores = self.all();
        let paths: Vec<&str> = match follow {
            Follow::Did(moved) => moved.iter().map(|moved| moved.from.as_str()).collect(),
            Follow::Goes { paths: Some(paths), .. } => paths.iter().map(String::as_str).collect(),
            _ => Vec::new(),
        };
        // The drive of another computer is in no list. Of what is on one
        // drive one path is enough.
        let mut tops: HashSet<&str> = HashSet::new();
        for folder in paths.into_iter().filter_map(|path| Some(split(path)?.0)) {
            if !tops.insert(folder) || tops.len() > FOLDERS_MAX {
                continue;
            }
            if let Ok(place) = self.finds.of(folder, false)
                && stores.iter().all(|store| store.place.store != place.store)
            {
                stores.push(self.store(place));
            }
        }
        stores
    }

    fn follows(&self, store: &Store, follow: &Follow) {
        let followed = match follow {
            Follow::Goes { job, paths: Some(paths) } => {
                let paths: HashSet<&str> = paths.iter().map(String::as_str).collect();
                store.goes(*job, |path| {
                    let mut at = Some(path);
                    while let Some(path) = at {
                        if paths.contains(path) {
                            return true;
                        }
                        at = split(path).map(|(above, _)| above);
                    }
                    false
                })
            }
            Follow::Goes { job, paths: None } => store.goes(*job, is_in_trash),
            Follow::Went { job } => store.went(*job, self),
            Follow::Did(moved) => moved.iter().try_for_each(|moved| store.follow(moved, self)),
        };
        if let Err(why) = followed {
            says(store, &why);
        }
    }
}

impl Others for Inner {
    fn store_of(&self, path: &str) -> io::Result<Arc<Store>> {
        let mut at = path;
        loop {
            let (folder, _) = split(at).ok_or(io::ErrorKind::NotFound)?;
            match self.finds.of(folder, true) {
                // It went since, as a folder in the Trash does that is emptied
                // right away: it was on the drive of the one above it, unless
                // the drive itself is gone.
                Err(why) if why.raw_os_error() == Some(libc::ENOENT) && !is_away(folder) => {
                    at = folder;
                }
                found => return found.map(|place| self.store(place)),
            }
        }
    }

    fn is_on(&self, folder: &str, place: &Place) -> io::Result<bool> {
        self.finds.is_on(folder, place.top.as_deref())
    }

    fn percent(&self) -> u32 {
        self.settings().versions.percent
    }
}

/// How many folders of one act are looked at to find a drive that is in no
/// list: that of another computer.
const FOLDERS_MAX: usize = 1_000;

/// Whether `folder`, which is not there, can be so since its drive is not: it
/// is the place of one, or on another machine.
fn is_away(folder: &str) -> bool {
    let elsewhere = ["/network/", "/phones/"].iter().any(|top| folder.starts_with(top));
    elsewhere || split(folder).is_some_and(|(above, _)| above == DRIVES)
}

/// Whether `path` is in a Trash, by the names of the folders on the way.
fn is_in_trash(path: &str) -> bool {
    path.match_indices(&format!("/{}/", trash::FILES)).any(|(at, _)| {
        let bin = &path[..at];
        let name = bin.rsplit('/').next().unwrap_or_default();
        let number = name.strip_prefix(".Trash-").and_then(|uid| uid.parse::<u32>().ok());
        number.is_some() || bin.ends_with(&format!("/{}", trash::IN_HOME))
    })
}

#[cfg(test)]
pub(crate) mod tests;
