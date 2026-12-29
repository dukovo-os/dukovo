// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The versions of what is on one drive: a folder for each document, with
//! its [`Index`] and a file for each version.
//!
//! **What is on the disk counts.** A version is copied under the name of a
//! part, written out, given its number, and only then listed; the index is
//! written whole beside the old one and takes its name in one step. What
//! goes is taken off the list first. So whenever the power fails, what is
//! listed is there whole, and what is not listed was never promised to
//! anybody: it is removed when the store is looked through the next time.
//!
//! A drive with FAT does not replace in one step: pulled out in that moment
//! it has neither list. So where there is none, all versions stay. The list
//! ([`Store::list_of`]) is the one that was to be the new one, or is made of
//! the versions themselves and of what is in memory. If that is nothing, only
//! the content is left to say which file the document is: the file that holds
//! what the newest version does, for whoever may read every file. A list that
//! cannot be written is made again each time. Only one that was given away
//! says that all of it goes.
//!
//! **Anybody's drive can be attached.** What lies in a store and is no
//! document is left alone, and one whose lists would take too much memory is
//! not read at all.
//!
//! **What is in memory** ([`Table`]) is what the indexes say, to find a
//! document by its path or by which file it is. It is held for a moment only,
//! and never while the disk is waited for. Whoever changes a document has its
//! turn ([`Store::turn`]), so that two apps can keep two files at the same
//! time, and one after the other the same file. Nobody has two turns.
//!
//! Another computer can be at work in the store of a drive on the network,
//! and a stick can come back with other versions. So an index is read again
//! before it is changed, and the folder is looked through again when anything
//! but this store made or removed one there.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};

use file_job::files::{Files, Held, Kind, reach};
use file_job::system::System;
use file_job::why::{because, error, why};
use file_work::apps::Refused;
use file_work::plan::{Moment, Seen};
use file_work::said::Why;
use file_work::versions::{Keeper, Kept, NoVersions};
use file_work::{names, split};
use sysapi::dir::Dir;
use sysapi::fs::may_access;

use super::Moved;
use super::disk::Disk;
use super::index::{Identity, Index, LAST_MAX, Row};
use super::place::Place;
use super::thin;
use crate::documents::open_file;
use crate::report::report;

/// The file of a document's folder that says what is in it.
const INDEX: &str = "index.json";

/// The one that is written beside it.
const NEW: &str = "index.new";

/// What the index is called of a document that goes with all its versions,
/// until the last one is gone.
const GONE: &str = "index.gone";

/// The largest index that is read. One has some hundred versions.
const INDEX_MAX: u64 = 16 << 20;

/// The most memory that the lists of one store may take, in bytes: a drive of
/// anybody's can be attached. Those of a million versions take less.
const ALL_MAX: u64 = if cfg!(test) { 16 << 20 } else { 256 << 20 };

/// What a document takes in memory beside its list, in bytes, whether or not
/// it can be read.
const DOCUMENT: u64 = 256;

/// The most files that a document's folder has: its versions, and what a crash
/// left of some.
const FILES_MAX: usize = 2 * thin::ROWS;

/// Marks the parts of versions, as a job's have its own mark.
const MARK: u32 = 0x7665_7273;

/// How often a copy is begun of a file that somebody writes to meanwhile.
const TRIES: usize = 3;

/// What stays free on a drive beside the version and the document that is
/// to be saved next, in bytes: a version is never why there is no room for
/// the document itself.
const SPARE: u64 = 16 << 20;

/// For how long another computer may still be at work on what is not listed,
/// in seconds.
const THEIRS: i64 = 24 * 60 * 60;

/// How long a file has to be as it is, in seconds, until the time of its
/// last change says that it is: two changes at almost the same time can have
/// the same.
const SETTLED: i64 = if cfg!(test) { 0 } else { 2 };

/// How much is compared at a time.
const PIECE: usize = 1 << 18;

/// The name of a document's folder.
pub type Id = String;

/// The turn with a document.
type Turn = Arc<Mutex<()>>;

/// The store of one drive.
pub struct Store {
    /// Where it is.
    pub place: Place,
    disk: Arc<dyn Disk>,
    table: Mutex<Table>,
    /// Held while the folders of the store are looked through, and while one
    /// is made or removed.
    folders: Mutex<()>,
}

/// What the store's folder looked like: the same as long as none is made or
/// removed in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tag {
    dev: u64,
    ino: u64,
    changed: Moment,
}

/// What the indexes say.
#[derive(Default)]
struct Table {
    /// The folder as it was then; none before it was looked through.
    tag: Option<Tag>,
    /// The folder as it was when its lists were too much to be read.
    too_large: Option<Tag>,
    documents: HashMap<Id, Arc<Index>>,
    /// The documents that are not away, by their paths.
    paths: BTreeMap<String, Id>,
    files: HashMap<Identity, Id>,
    turns: HashMap<Id, Turn>,
    /// What jobs that run may delete for good.
    going: HashMap<u64, Vec<Id>>,
}

/// A copy that somebody asks for.
#[derive(Clone, Debug)]
pub struct Asks<'a> {
    /// The app that does.
    pub app: &'a str,
    /// At what moment of the person's work.
    pub why: Kept,
    /// The time on the wall.
    pub now: Moment,
    /// Whether that is by a clock that was set.
    pub is_set: bool,
    /// How much of the drive the versions of one app may take, in percent.
    pub percent: u32,
    /// Whether what is kept never was in the document's file.
    pub is_apart: bool,
}

/// What a document is to its store: its name there, and which file it is.
#[derive(Clone, Copy, Debug)]
pub struct Named<'a> {
    /// See [`Place::name_of`].
    pub name: &'a str,
    /// None if the drive does not say.
    pub identity: Option<Identity>,
    /// Whether it may be known by its content alone: for a program outside a
    /// sandbox. What a file holds does not say that it is a confined app's own.
    pub by_content: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Takes a turn that is free; none if somebody has it.
fn try_lock(turn: &Turn) -> Option<MutexGuard<'_, ()>> {
    match turn.try_lock() {
        Ok(turn) => Some(turn),
        Err(TryLockError::Poisoned(turn)) => Some(turn.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

fn is_missing(error: &io::Error) -> bool {
    error.raw_os_error() == Some(libc::ENOENT)
}

/// Why a store is not read whose lists would take more than [`ALL_MAX`].
fn too_large() -> io::Error {
    io::Error::new(io::ErrorKind::FileTooLarge, "the lists of versions are too large")
}

/// `why` something could not be read, as `InvalidData` where it is no document
/// and stays none until somebody changes it.
fn as_odd(why: io::Error) -> io::Error {
    use libc::{EACCES, EISDIR, ELOOP, ENOTDIR, ENXIO, EPERM};
    let is_odd = match why.raw_os_error() {
        Some(number) => matches!(number, EACCES | EISDIR | ELOOP | ENOTDIR | ENXIO | EPERM),
        // What is no file, or is too large.
        None => why.kind() == io::ErrorKind::Other,
    };
    if is_odd { io::Error::new(io::ErrorKind::InvalidData, why) } else { why }
}

fn no_versions(error: &io::Error) -> Refused {
    Refused::NotKept(NoVersions::Drive(why(error)))
}

impl Tag {
    fn of(folder: &Dir) -> io::Result<Tag> {
        let seen = System.facts_of(Held::Folder(folder))?.seen;
        Ok(Tag { dev: seen.dev, ino: seen.ino, changed: seen.changed })
    }
}

impl Table {
    /// Has the document `id` be as `index` says. Gives those that lost their
    /// path or their file to it, since what is there now is this one.
    fn put(&mut self, id: &str, index: Index) -> Vec<Id> {
        self.drop_claims(id);
        let mut others = BTreeSet::new();
        if !index.away
            && let Some(other) = self.paths.insert(index.path.clone(), id.to_owned())
        {
            self.change(&other, |other| other.away = true);
            others.insert(other);
        }
        if let Some(identity) = index.identity
            && let Some(other) = self.files.insert(identity, id.to_owned())
        {
            self.change(&other, |other| other.identity = None);
            others.insert(other);
        }
        self.documents.insert(id.to_owned(), Arc::new(index));
        others.into_iter().collect()
    }

    fn change(&mut self, id: &str, change: impl FnOnce(&mut Index)) {
        if let Some(index) = self.documents.get_mut(id) {
            change(Arc::make_mut(index));
        }
    }

    /// Takes the path and the file of `id` out of the two lists, as far as
    /// they are still its own.
    fn drop_claims(&mut self, id: &str) {
        let Some(index) = self.documents.get(id) else { return };
        if self.paths.get(&index.path).is_some_and(|of| of == id) {
            self.paths.remove(&index.path);
        }
        if let Some(identity) = index.identity
            && self.files.get(&identity).is_some_and(|of| of == id)
        {
            self.files.remove(&identity);
        }
    }

    fn remove(&mut self, id: &str) {
        self.drop_claims(id);
        self.documents.remove(id);
    }
}

impl Store {
    /// The store at `place`, which need not be there.
    #[must_use]
    pub fn new(place: Place, disk: Arc<dyn Disk>) -> Store {
        Store { place, disk, table: Mutex::default(), folders: Mutex::new(()) }
    }

    fn table(&self) -> MutexGuard<'_, Table> {
        lock(&self.table)
    }

    fn turn(&self, id: &str) -> Turn {
        self.table().turns.entry(id.to_owned()).or_default().clone()
    }

    // The folder, and what is in memory of it.

    /// The store's folder, with the table as it is there; none if there is no
    /// store.
    ///
    /// # Errors
    ///
    /// What reading it fails with.
    fn folder(&self) -> io::Result<Option<Dir>> {
        let folder = match reach(&System, &self.place.store) {
            Err(why) if is_missing(&why) => {
                *self.table() = Table::default();
                return Ok(None);
            }
            folder => folder?,
        };
        let tag = Tag::of(&folder)?;
        if self.table().tag != Some(tag) {
            let _folders = lock(&self.folders);
            let tag = Tag::of(&folder)?;
            if self.table().tag != Some(tag) {
                self.look_through(&folder, tag)?;
            }
        }
        Ok(Some(folder))
    }

    /// Reads all indexes, and removes what a crash left.
    fn look_through(&self, folder: &Dir, tag: Tag) -> io::Result<()> {
        if self.table().too_large == Some(tag) {
            return Err(too_large());
        }
        let (mut there, mut lost) = (HashSet::new(), Vec::new());
        let (mut is_all, mut weight) = (true, 0);
        let mut names = folder.names_iter()?;
        while let Some(name) = names.read()? {
            let Some(name) = name.into_string().ok().filter(|name| is_id(name)) else { continue };
            weight += DOCUMENT;
            if weight > ALL_MAX {
                *self.table() = Table { too_large: Some(tag), ..Table::default() };
                report(&format!("{}: {}", self.place.store, too_large()));
                return Err(too_large());
            }
            let turn = self.turn(&name);
            // Whoever has it writes down what they find themselves.
            let Some(_turn) = try_lock(&turn) else {
                there.insert(name);
                continue;
            };
            match self.look_into(folder, &name) {
                Ok(Some(index)) => {
                    weight += index.weight();
                    // A power cut came before the one that lost its path
                    // was written down.
                    let rival = self.rival(&name, &index);
                    let away = rival.is_some_and(|other| !self.is_rather(&index, &other));
                    let index = Index { away: index.away || away, ..index };
                    lost.extend(self.put(&name, index));
                    lost.extend(away.then(|| name.clone()));
                    there.insert(name);
                }
                Ok(None) => {}
                Err(why) => {
                    // What is no list stays none. The drive may give another
                    // one the next time.
                    is_all &= why.kind() == io::ErrorKind::InvalidData;
                    report(&format!("{}/{name}: {why}", self.place.store));
                }
            }
        }
        let mut table = self.table();
        let gone: Vec<Id> =
            table.documents.keys().filter(|id| !there.contains(*id)).cloned().collect();
        gone.iter().for_each(|id| table.remove(id));
        table.tag = is_all.then_some(tag);
        drop(table);
        self.write_down(folder, &lost);
        Ok(())
    }

    /// Another document that has the path of `index`, which is that of the
    /// document `id`.
    fn rival(&self, id: &str, index: &Index) -> Option<Arc<Index>> {
        let table = self.table();
        let other = table.paths.get(&index.path).filter(|other| *other != id && !index.away)?;
        table.documents.get(other).cloned()
    }

    /// Whether `one` is rather the document at its path than `other`, which
    /// has the same: the one whose file is there, or else the one of which
    /// something was kept later.
    fn is_rather(&self, one: &Index, other: &Index) -> bool {
        let now = identity_at(&self.place.path_of(&one.path));
        let is_it = |index: &Index| now.is_some() && index.identity == now;
        if is_it(one) != is_it(other) {
            return is_it(one);
        }
        let last = |index: &Index| {
            index.rows.last().map(|row| (row.since.unwrap_or(row.moment.0), row.number))
        };
        last(one) > last(other)
    }

    /// Reads the index of the document `id` and removes what is not in it;
    /// none if there is no version, and then the folder is gone too.
    fn look_into(&self, folder: &Dir, id: &str) -> io::Result<Option<Index>> {
        let at = folder.dir_at(id).map_err(as_odd)?;
        let names = names_in(&at)?;
        let has = |name: &str| names.iter().any(|there| there == name);
        let is_lost = !has(INDEX) && !has(GONE);
        let is_new = self.known(id).is_none();
        if is_lost && is_new && names.iter().any(|name| self.may_be_in_work(&at, name)) {
            // Another computer that is at work here has its first list written
            // soon. Until then nobody can say what is not in it.
            return Ok(None);
        }
        let index = self.list_of(&at, id)?;
        let goes = index.is_none() && has(GONE);
        let (mut is_empty, mut is_written) = (true, None);
        for name in names.into_iter().filter(|name| !goes || name != GONE) {
            let is_listed = match &index {
                Some(index) => {
                    let number = name.parse().ok();
                    // As long as a lost list is not written, the one beside
                    // it is all there is.
                    name == INDEX
                        || is_lost && name == NEW
                        || number.is_some_and(|number| index.row(number).is_some())
                }
                None => false,
            };
            let is_ours = is_version(&name)
                || [NEW, GONE].contains(&&*name)
                || names::is_part_of(&name, MARK);
            if is_listed || !is_ours || self.may_be_in_work(&at, &name) {
                is_empty = false;
                continue;
            }
            // An older list, which has it still, is not to come back.
            let written = &mut is_written;
            let written = written.get_or_insert_with(|| self.disk.sync_folder(&at).is_ok());
            if !*written || self.disk.remove(&at, &name).is_err() {
                is_empty = false;
            }
        }
        if index.is_none() && is_empty && !self.may_be_in_work(folder, id) {
            self.remove_last(folder, id, &at, goes)?;
        }
        Ok(index)
    }

    /// Removes the folder `at` of the document `id`, which has no version any
    /// more; if it `goes` by [`GONE`], that has to be the last in it.
    fn remove_last(&self, folder: &Dir, id: &str, at: &Dir, goes: bool) -> io::Result<()> {
        if goes {
            self.disk.sync_folder(at)?;
            self.disk.remove(at, GONE)?;
        }
        self.disk.remove_folder(folder, id)
    }

    /// What is in memory of the document `id`, if that says which file it is.
    fn known(&self, id: &str) -> Option<Arc<Index>> {
        self.table().documents.get(id).filter(|known| !known.is_found()).cloned()
    }

    /// The list of the document `id`, whose folder is `at`: the one that is
    /// written there, or made again if it was lost. None if the document has no
    /// version, or goes with all of them. The caller has its turn.
    fn list_of(&self, at: &Dir, id: &str) -> io::Result<Option<Index>> {
        if let Some(index) = read_index(at)? {
            return Ok(Some(index));
        }
        let names = names_in(at)?;
        if names.iter().any(|name| name == GONE) {
            return Ok(None);
        }
        self.list_again(at, id, &names)
    }

    /// As [`Store::list_of`], for a caller that has not its turn. There is none
    /// yet while whoever has it writes the first.
    fn list_to_show(&self, at: &Dir, id: &str) -> io::Result<Option<Index>> {
        if let Some(index) = read_index(at)? {
            return Ok(Some(index));
        }
        let turn = self.turn(id);
        let Some(_turn) = try_lock(&turn) else { return Ok(None) };
        self.list_of(at, id)
    }

    /// The list of the document `id` that lost its own, whose folder `at` has
    /// `names`; none if it has no version.
    fn list_again(&self, at: &Dir, id: &str, names: &[String]) -> io::Result<Option<Index>> {
        let is_one = |name: &&String| is_version(name) && !name.starts_with('0');
        let numbers = names.iter().filter(is_one).filter_map(|name| name.parse().ok());
        let numbers: BTreeSet<u64> = numbers.collect();
        if numbers.is_empty() {
            return Ok(None);
        }
        let new = at.read(NEW, INDEX_MAX).ok().and_then(|(text, _)| Index::read(&text).ok());
        if let Some(mut index) = new {
            index.rows.retain(|row| numbers.contains(&row.number));
            if !index.rows.is_empty() {
                // If it cannot be written, as on a drive that is full or only
                // to be read, it is made again the next time.
                let _ = self.take_new(at);
                return Ok(Some(index));
            }
        }
        let known = self.known(id);
        let mut rows = Vec::with_capacity(numbers.len());
        for number in numbers {
            let facts = System.facts(at, &number.to_string())?;
            let Some(facts) = facts.filter(|facts| facts.kind == Kind::File) else { continue };
            let (moment, size) = (facts.seen.modified, facts.seen.size);
            let row = known.as_ref().and_then(|known| known.row(number)).cloned();
            let row = row.filter(|row| row.size == size);
            let found = || Row { number, moment, since: None, size, why: None, by: Keeper::Found };
            rows.push(row.unwrap_or_else(found));
        }
        if rows.is_empty() {
            return Ok(None);
        }
        let mut index = Index::found(rows);
        if let Some(known) = known {
            let last = index.last.max(known.last);
            index = Index { last, changed: None, rows: index.rows, ..Index::clone(&known) };
        }
        // As above, it is made again if it cannot be written.
        let _ = self.write_index(at, &index);
        Ok(Some(index))
    }

    /// Whether another computer may be about to list `name`.
    fn may_be_in_work(&self, at: &Dir, name: &str) -> bool {
        if !self.place.remote {
            return false;
        }
        let Ok(Some(facts)) = System.facts(at, name) else { return true };
        (seconds() - facts.seen.modified.0).abs() < THEIRS
    }

    /// Makes or removes a folder in `folder` by `work`, without having all
    /// of them looked through for it.
    fn with_folders<T>(&self, folder: &Dir, work: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        let _folders = lock(&self.folders);
        let before = Tag::of(folder)?;
        let done = work();
        let after = Tag::of(folder)?;
        let mut table = self.table();
        if table.tag == Some(before) {
            table.tag = Some(after);
        }
        done
    }

    /// Has the document `id` be as `index` says. Gives those that lost their
    /// path or their file to it, for [`Store::write_down`].
    fn put(&self, id: &str, index: Index) -> Vec<Id> {
        self.table().put(id, index)
    }

    /// Writes down what the table says of these documents: that another has
    /// their path or their file now. If it cannot be, the later one of two
    /// has the path when they are read the next time.
    fn write_down(&self, folder: &Dir, ids: &[Id]) {
        for id in ids {
            let turn = self.turn(id);
            let Some(_turn) = try_lock(&turn) else { continue };
            let Some(known) = self.table().documents.get(id).cloned() else { continue };
            let written = folder.dir_at(id).and_then(|at| {
                let Some(index) = read_index(&at)? else { return Ok(()) };
                let new = Index { away: known.away, identity: known.identity, ..index.clone() };
                if new == index { Ok(()) } else { self.write_index(&at, &new) }
            });
            if let Err(why) = written {
                report(&format!("{}/{id}: {why}", self.place.store));
            }
        }
    }

    /// What the folder `at` of the document `id` says, and what is known
    /// since: another document can have its path or its file.
    fn read(&self, at: &Dir, id: &str) -> io::Result<Option<Index>> {
        let Some(mut index) = self.list_of(at, id)? else { return Ok(None) };
        let table = self.table();
        let is_anothers = |of: Option<&Id>| of.is_some_and(|of| of != id);
        index.away |= is_anothers(table.paths.get(&index.path));
        if index.identity.is_some_and(|identity| is_anothers(table.files.get(&identity))) {
            index.identity = None;
        }
        Ok(Some(index))
    }

    fn write_index(&self, at: &Dir, index: &Index) -> io::Result<()> {
        match self.disk.remove(at, NEW) {
            Err(why) if !is_missing(&why) => return Err(why),
            _ => {}
        }
        let written = self.disk.create(at, NEW).and_then(|file| {
            self.disk.write(&file, &serde_json::to_vec(index)?)?;
            self.disk.sync(&file)?;
            self.disk.replace(at, NEW, INDEX)
        });
        if written.is_err() {
            let _ = self.disk.remove(at, NEW);
        }
        written?;
        self.disk.sync_folder(at)
    }

    // Finding a document.

    /// The document that the file `named` is: by its path, or else by which
    /// file it is.
    fn find(&self, named: Named<'_>) -> Option<Id> {
        let (by_path, by_file, was) = {
            let table = self.table();
            let by_path = table.paths.get(named.name).cloned();
            let by_file = named.identity.and_then(|identity| table.files.get(&identity).cloned());
            let was = by_file.as_ref().and_then(|id| table.documents.get(id));
            let was = was.map(|index| index.path.clone());
            (by_path, by_file, was)
        };
        match (by_path, by_file) {
            // Another document is there now if it left its own place: it was
            // moved over this one.
            (Some(path), Some(file)) if path != file => {
                let is_there = was.is_some_and(|was| self.is_there(&was).unwrap_or(true));
                Some(if is_there { path } else { file })
            }
            (path, file) => path.or(file),
        }
    }

    /// Has the list that was written beside the old one in `at` be the list.
    fn take_new(&self, at: &Dir) -> io::Result<()> {
        // Nobody knows whether it is on the disk whole.
        self.disk.sync(&at.open_at(NEW, false)?.into())?;
        self.disk.replace(at, NEW, INDEX)?;
        self.disk.sync_folder(at)
    }

    /// The document that the file `named` is, also if it lost its list and
    /// with that its name: its newest version holds what the file does
    /// ([`Named::by_content`]).
    fn know(&self, folder: &Dir, named: Named<'_>) -> Option<Id> {
        let found = self.find(named);
        if found.is_some() || !named.by_content {
            return found;
        }
        let nobodys = self.documents(Index::is_found);
        if nobodys.is_empty() {
            return None;
        }
        let path = self.place.path_of(named.name);
        let (above, name) = split(&path)?;
        let file = open_file(&reach(&System, above).ok()?, name, false).ok()?;
        let size = System.facts_of(Held::File(&file)).ok()?.seen.size;
        if size == 0 {
            // Any file can be as empty.
            return None;
        }
        nobodys.into_iter().find(|id| {
            let index = self.table().documents.get(id).cloned();
            let newest = index.as_ref().and_then(|index| index.rows.last());
            newest.filter(|newest| newest.size == size).is_some_and(|newest| {
                let at = folder.dir_at(id);
                let version = at.and_then(|at| at.open_at(newest.number.to_string(), false));
                version.and_then(|version| is_same(&file, &version.into())).unwrap_or(false)
            })
        })
    }

    /// Whether the document `id`, as which the file `named` was known, still is
    /// that file, or nobody's.
    fn may_be(&self, id: &str, named: Named<'_>) -> bool {
        let is_found = self.table().documents.get(id).map(|index| index.is_found());
        is_found.is_some_and(|is_found| {
            is_found && named.by_content || self.find(named).as_deref() == Some(id)
        })
    }

    /// Whether a file is at the place `name`.
    ///
    /// # Errors
    ///
    /// When that cannot be told, as on a drive that is gone.
    fn is_there(&self, name: &str) -> io::Result<bool> {
        let path = self.place.path_of(name);
        let Some((folder, name)) = split(&path) else { return Ok(true) };
        match reach(&System, folder).and_then(|folder| System.facts(&folder, name)) {
            Ok(facts) => Ok(facts.is_some()),
            // A folder on the way is gone, or is something else now.
            Err(why) if matches!(why.raw_os_error(), Some(libc::ENOENT | libc::ENOTDIR)) => {
                Ok(false)
            }
            Err(why) => Err(why),
        }
    }

    /// The versions of the file `named`, the last one first.
    ///
    /// # Errors
    ///
    /// What reading them fails with.
    pub fn list(&self, named: Named<'_>) -> io::Result<Vec<Row>> {
        let Some(folder) = self.folder()? else { return Ok(Vec::new()) };
        let Some(id) = self.know(&folder, named) else { return Ok(Vec::new()) };
        let listed = folder.dir_at(&id).and_then(|at| self.list_to_show(&at, &id));
        let mut index = match listed {
            Ok(index) => index.unwrap_or_else(|| Index::new(String::new(), None)),
            Err(why) if is_missing(&why) => return Ok(Vec::new()),
            Err(why) => return Err(why),
        };
        index.rows.reverse();
        Ok(index.rows)
    }

    /// The version `number` of the file `named`, and its content, to be read.
    ///
    /// # Errors
    ///
    /// ENOENT when there is none, and what opening it fails with.
    pub fn open(&self, named: Named<'_>, number: u64) -> io::Result<(Row, File)> {
        let missing = || error(libc::ENOENT);
        let folder = self.folder()?.ok_or_else(missing)?;
        let id = self.know(&folder, named).ok_or_else(missing)?;
        let at = folder.dir_at(&id)?;
        let index = self.list_to_show(&at, &id)?.ok_or_else(missing)?;
        let row = index.row(number).ok_or_else(missing)?.clone();
        at.open_at(number.to_string(), false).map(|file| (row, File::from(file)))
    }

    /// Why a file of `size` bytes will have no version here, if so, as far as
    /// can be told without making one. `percent` is as in [`Asks`].
    #[must_use]
    pub fn refuses(&self, size: u64, percent: u32) -> Option<NoVersions> {
        let drive = |why| Some(NoVersions::Drive(why));
        let mut path = self.place.store.clone();
        let mut folder = reach(&System, &path);
        if folder.as_ref().is_err_and(is_missing) {
            // It is made when it is needed, if the person may.
            path = self.place.top.clone()?;
            folder = reach(&System, &path);
        }
        let folder = match folder {
            Ok(folder) => folder,
            Err(error) => return drive(why(&error)),
        };
        if folder.statvfs().is_ok_and(|stats| stats.f_flag & libc::ST_RDONLY != 0) {
            return drive(Why::ReadOnly);
        }
        if !may_access(Path::new(&path), libc::W_OK | libc::X_OK) {
            return drive(Why::Denied);
        }
        (size > self.most(&folder, percent)).then_some(NoVersions::TooLarge)
    }

    // Keeping.

    /// Keeps `file`, which is `named` so, as it is now, unless its newest
    /// version is the same. The store is there.
    ///
    /// # Errors
    ///
    /// Why there is no new version. Those that there were are as they were.
    pub fn keep(&self, named: Named<'_>, file: &File, asks: &Asks<'_>) -> Result<(), Refused> {
        let failed = |why: io::Error| no_versions(&why);
        let folder = self.folder().map_err(failed)?.ok_or_else(|| failed(error(libc::ENOENT)))?;
        let seen = System.facts_of(Held::File(file)).map_err(failed)?.seen;
        let room = self.most(&folder, asks.percent);
        let (id, others) = loop {
            let known = self.know(&folder, named);
            let Some(id) = known.or_else(|| self.new_document(named)) else { continue };
            let turn = self.turn(&id);
            let _turn = lock(&turn);
            // It may have gone, or be another file's, since somebody else had
            // the turn.
            if !self.may_be(&id, named) {
                continue;
            }
            let kept = self.keep_in(&folder, &id, named, (file, &seen), (asks, room));
            match kept {
                Ok(others) => break (id, others),
                Err(why) => {
                    self.read_again(&folder, &id);
                    return Err(why);
                }
            }
        };
        self.write_down(&folder, &others);
        self.make_room(&folder, &Keeper::App(asks.app.to_owned()), room, Some(&id));
        Ok(())
    }

    /// The most bytes that the versions of one app may take on the drive.
    fn most(&self, folder: &Dir, percent: u32) -> u64 {
        let all = self.disk.room(folder).map(|room| room.all);
        all.map_or(u64::MAX, |all| all / 100 * u64::from(percent))
    }

    /// Takes the file `named` in as a document that has no versions yet, and
    /// no folder; none if somebody else just did.
    fn new_document(&self, named: Named<'_>) -> Option<Id> {
        let id = format!("{:08x}{:08x}", System.random(), System.random());
        let mut table = self.table();
        let is_known = table.paths.contains_key(named.name)
            || named.identity.is_some_and(|identity| table.files.contains_key(&identity));
        if is_known {
            return None;
        }
        table.put(&id, Index::new(named.name.to_owned(), named.identity));
        Some(id)
    }

    /// Has the table say of the document `id` what is on the disk, after
    /// something failed, and removes what that left.
    fn read_again(&self, folder: &Dir, id: &str) {
        match self.with_folders(folder, || self.look_into(folder, id)) {
            Ok(Some(index)) => {
                self.put(id, index);
            }
            Ok(None) => self.table().remove(id),
            Err(why) => {
                let mut table = self.table();
                table.remove(id);
                if !is_missing(&why) {
                    // Nobody knows what it is: it is looked at again.
                    table.tag = None;
                }
            }
        }
    }

    /// Keeps a version of the document `id`, whose turn the caller has.
    /// Gives those that lost their path to it.
    fn keep_in(
        &self,
        folder: &Dir,
        id: &str,
        named: Named<'_>,
        (file, seen): (&File, &Seen),
        (asks, room): (&Asks<'_>, u64),
    ) -> Result<Vec<Id>, Refused> {
        let size = seen.size;
        let failed = |why: io::Error| no_versions(&why);
        let too_large = Err(Refused::NotKept(NoVersions::TooLarge));
        let at = match folder.dir_at(id) {
            Err(why) if is_missing(&why) && size > room => return too_large,
            _ => self.enter(folder, id).map_err(failed)?,
        };
        let was = self.list_of(&at, id).map_err(failed)?;
        let mut index = was.clone().unwrap_or_else(|| {
            // Those of a document that comes from another drive and turns out
            // to be this one have lower numbers (see `adopt`).
            let last = if asks.is_set { u64::try_from(asks.now.0).unwrap_or(0) } else { 0 };
            Index { last, ..Index::new(String::new(), None) }
        });
        named.name.clone_into(&mut index.path);
        let is_as_it_was = !asks.is_apart
            && named.identity.is_some()
            && index.identity == named.identity
            && index.changed == Some(seen.changed);
        (index.away, index.identity) = (false, named.identity);
        let is_same = match index.rows.last() {
            Some(newest) if newest.size == size => {
                let newest = at.open_at(newest.number.to_string(), false).map(File::from);
                match newest {
                    Ok(_) if is_as_it_was => true,
                    Ok(newest) => is_same(file, &newest).map_err(failed)?,
                    // It is listed and gone: there is to be one again.
                    Err(why) if is_missing(&why) => false,
                    Err(why) => return Err(failed(why)),
                }
            }
            _ => false,
        };
        let mut goes = BTreeSet::new();
        if is_same {
            if let Some(newest) = index.rows.last_mut().filter(|_| asks.why == Kept::Saved) {
                newest.why = Some(Kept::Saved);
            }
            index.changed = settled(seen).filter(|_| !asks.is_apart);
        } else {
            if size > room {
                return too_large;
            }
            let (number, seen) = self.copy_in(&at, file, index.last).map_err(failed)?;
            let size = seen.size;
            index.last = number;
            index.changed = settled(&seen).filter(|_| !asks.is_apart);
            index.rows.push(Row {
                number,
                moment: asks.now,
                since: asks.is_set.then_some(asks.now.0),
                size,
                why: Some(asks.why),
                by: Keeper::App(asks.app.to_owned()),
            });
            let by = Keeper::App(asks.app.to_owned());
            goes = thinned(&mut index.rows, size, asks.is_set.then_some(asks.now.0), &by);
        }
        // One that was made again is perhaps in memory alone.
        let is_written =
            was.as_ref() == Some(&index) && System.facts(&at, INDEX).map_err(failed)?.is_some();
        if !is_written {
            self.write_index(&at, &index).map_err(failed)?;
        }
        self.remove_files(&at, &goes);
        Ok(self.put(id, index))
    }

    /// The folder of the document `id`, made if there is none.
    fn enter(&self, folder: &Dir, id: &str) -> io::Result<Dir> {
        match folder.dir_at(id) {
            Err(why) if is_missing(&why) => {
                self.with_folders(folder, || self.disk.make_folder(folder, id))?;
                self.disk.sync_folder(folder)?;
                folder.dir_at(id)
            }
            at => at,
        }
    }

    /// Copies `from` into the folder `at`, where the number given last is
    /// `last`. Gives its number, which is not listed yet, and what the file
    /// was then.
    fn copy_in(&self, at: &Dir, from: &File, last: u64) -> io::Result<(u64, Seen)> {
        for _ in 0..TRIES {
            let before = System.facts_of(Held::File(from))?.seen;
            let number = last + 1;
            let part = names::part(&number.to_string(), MARK, System.random());
            let copied = self.copy_as(at, from, &part, before.size).and_then(|size| {
                let after = System.facts_of(Held::File(from))?.seen;
                // Somebody wrote to it: what is in the copy was perhaps never
                // in the file at one time.
                (after == before && size == before.size).then_some(()).ok_or(because(Why::Changed))
            });
            let named = copied.and_then(|()| self.name_part(at, &part, number));
            match named {
                Ok(number) => return Ok((number, before)),
                Err(error) => {
                    let _ = self.disk.remove(at, &part);
                    if why(&error) != Why::Changed {
                        return Err(error);
                    }
                }
            }
        }
        Err(because(Why::Changed))
    }

    /// Copies `from` to the new file `part` and has it on the disk. Gives how
    /// many bytes it is.
    fn copy_as(&self, at: &Dir, from: &File, part: &str, size: u64) -> io::Result<u64> {
        let to = self.disk.create(at, part)?;
        if !self.disk.share(from, &to)? {
            let needs = size.saturating_mul(2).saturating_add(SPARE);
            if self.disk.room(at).is_some_and(|room| room.free < needs) {
                return Err(error(libc::ENOSPC));
            }
            self.disk.copy(from, &to, size)?;
        }
        self.disk.sync(&to)?;
        Ok(System.facts_of(Held::File(&to))?.seen.size)
    }

    /// Gives `part` the number `number`, or the next one that is free: one
    /// that is not listed may be there after a crash.
    fn name_part(&self, at: &Dir, part: &str, mut number: u64) -> io::Result<u64> {
        loop {
            if number > LAST_MAX {
                return Err(error(libc::EOVERFLOW));
            }
            match self.disk.rename(at, part, &number.to_string()) {
                Err(why) if why.kind() == io::ErrorKind::AlreadyExists => number += 1,
                Err(why) => return Err(why),
                Ok(()) => break,
            }
        }
        self.disk.sync_folder(at)?;
        Ok(number)
    }

    /// Removes versions that are listed no more. One that cannot be removed
    /// is when the store is looked through the next time.
    fn remove_files(&self, at: &Dir, numbers: &BTreeSet<u64>) {
        for number in numbers {
            let _ = self.disk.remove(at, &number.to_string());
        }
    }

    // What goes.

    /// Has the versions that `by` kept take no more than `most` bytes. A
    /// document that somebody is at work on is passed over. The newest version
    /// of `kept` stays.
    fn make_room(&self, folder: &Dir, by: &Keeper, most: u64, kept: Option<&str>) {
        let mut rows = Vec::new();
        for (id, index) in &self.table().documents {
            let newest = index.rows.last().map(|row| row.number);
            let theirs = index.rows.iter().filter(|row| row.by == *by);
            rows.extend(theirs.map(|row| thin::OfApp {
                document: id.clone(),
                number: row.number,
                since: row.since,
                size: row.size,
                newest: Some(row.number) == newest,
                stays: Some(row.number) == newest && Some(id.as_str()) == kept,
            }));
        }
        let mut goes: BTreeMap<Id, BTreeSet<u64>> = BTreeMap::new();
        for row in thin::of_app(rows, most) {
            goes.entry(row.document).or_default().insert(row.number);
        }
        for (id, numbers) in goes {
            let turn = self.turn(&id);
            let Some(_turn) = try_lock(&turn) else { continue };
            // Those that stay for now go the next time.
            let _ = self.drop_rows(folder, &id, |row| numbers.contains(&row.number));
        }
    }

    /// Removes the versions of the document `id` that `goes` says; the
    /// document if none is left. The caller has its turn.
    fn drop_rows(&self, folder: &Dir, id: &str, goes: impl Fn(&Row) -> bool) -> io::Result<()> {
        let dropped = folder.dir_at(id).and_then(|at| {
            let Some(mut index) = self.read(&at, id)? else { return Ok(()) };
            let gone: BTreeSet<u64> =
                index.rows.iter().filter(|row| goes(row)).map(|row| row.number).collect();
            if gone.is_empty() {
                return Ok(());
            }
            index.rows.retain(|row| !gone.contains(&row.number));
            if index.rows.is_empty() {
                return self.remove(folder, id);
            }
            self.write_index(&at, &index)?;
            self.remove_files(&at, &gone);
            self.put(id, index);
            Ok(())
        });
        dropped.inspect_err(|why| {
            report(&format!("{}/{id}: {why}", self.place.store));
            self.read_again(folder, id);
        })
    }

    /// Removes the document `id` with all its versions. The caller has its
    /// turn.
    fn remove(&self, folder: &Dir, id: &str) -> io::Result<()> {
        let at = folder.dir_at(id)?;
        // By this the rest goes after a crash too.
        match self.disk.replace(&at, INDEX, GONE) {
            // The list was lost, and there may be no room for another one.
            Err(why) if is_missing(&why) => _ = self.disk.create(&at, GONE)?,
            given => given?,
        }
        self.disk.sync_folder(&at)?;
        self.table().remove(id);
        for name in names_in(&at)?.iter().filter(|name| *name != GONE) {
            self.disk.remove(&at, name)?;
        }
        self.with_folders(folder, || self.remove_last(folder, id, &at, true))
    }

    /// Removes all versions that count for `app` ([`Keeper::app`]).
    ///
    /// # Errors
    ///
    /// What reading the store fails with, and why the versions of a document
    /// are still there. Those of the others are gone.
    pub fn clear(&self, app: &str) -> io::Result<()> {
        let Some(folder) = self.folder()? else { return Ok(()) };
        let mut cleared = Ok(());
        for id in self.documents(|index| index.rows.iter().any(|row| row.is_of(app))) {
            let turn = self.turn(&id);
            let _turn = lock(&turn);
            cleared = cleared.and(self.drop_rows(&folder, &id, |row| row.is_of(app)));
        }
        cleared
    }

    /// How many bytes and versions each app has here ([`Keeper::app`]).
    ///
    /// # Errors
    ///
    /// What reading the store fails with.
    pub fn used(&self) -> io::Result<BTreeMap<String, (u64, u64)>> {
        let mut used = BTreeMap::new();
        if self.folder()?.is_none() {
            return Ok(used);
        }
        for row in self.table().documents.values().flat_map(|index| &index.rows) {
            if let Some(app) = row.by.app() {
                let (bytes, count) = used.entry(app.to_owned()).or_insert((0, 0));
                *bytes = row.size.saturating_add(*bytes);
                *count += 1;
            }
        }
        Ok(used)
    }

    /// All who kept a version that is here.
    fn keepers(&self) -> HashSet<Keeper> {
        let table = self.table();
        table.documents.values().flat_map(|index| &index.rows).map(|row| row.by.clone()).collect()
    }

    /// The documents of which `is` is true.
    fn documents(&self, is: impl Fn(&Index) -> bool) -> Vec<Id> {
        let table = self.table();
        let documents = table.documents.iter().filter(|(_, index)| is(index));
        documents.map(|(id, _)| id.clone()).collect()
    }

    /// Looks through all documents: which are no longer where they were, and
    /// which versions go by their age and the room. `now` is the time in
    /// seconds from 1970, by a clock that is set.
    ///
    /// # Errors
    ///
    /// What reading the store fails with.
    pub fn look(&self, now: Option<i64>, percent: u32) -> io::Result<()> {
        let Some(folder) = self.folder()? else { return Ok(()) };
        for id in self.documents(|_| true) {
            let turn = self.turn(&id);
            let Some(_turn) = try_lock(&turn) else { continue };
            if let Err(why) = self.look_at(&folder, &id, now) {
                report(&format!("{}/{id}: {why}", self.place.store));
                self.read_again(&folder, &id);
            }
        }
        let most = self.most(&folder, percent);
        for by in self.keepers() {
            self.make_room(&folder, &by, most, None);
        }
        Ok(())
    }

    fn look_at(&self, folder: &Dir, id: &str, now: Option<i64>) -> io::Result<()> {
        let at = folder.dir_at(id)?;
        let Some(was) = self.read(&at, id)? else { return Ok(()) };
        let mut index = was.clone();
        if !index.away && !self.is_there(&index.path)? {
            index.away = true;
        }
        let mut goes = BTreeSet::new();
        if let Some(now) = now {
            for row in &mut index.rows {
                // A moment that is still to come was said by a clock that
                // was wrong then.
                row.since = Some(row.since.map_or(now, |since| since.min(now)));
            }
            goes = thin::by_age(&index.rows, now);
            index.rows.retain(|row| !goes.contains(&row.number));
        }
        if index != was {
            self.write_index(&at, &index)?;
            self.remove_files(&at, &goes);
            self.put(id, index);
        }
        Ok(())
    }

    // Following files.

    /// The documents at `name` or beneath it, each with its path from there.
    fn beneath(&self, name: &str) -> Vec<(Id, String)> {
        let table = self.table();
        let itself = table.paths.get_key_value(name);
        // Those in a folder follow each other in the list.
        let top = if name.is_empty() { String::new() } else { format!("{name}/") };
        let within = table.paths.range(top.clone()..);
        let within = within.take_while(|(path, _)| path.starts_with(&top));
        let all = itself.into_iter().chain(within.filter(|(path, _)| *path != name));
        all.map(|(path, id)| (id.clone(), path[name.len()..].to_owned())).collect()
    }

    /// Takes that something was `moved`, on this drive or to another one of
    /// `others`. Where the same was there before, that has the versions that
    /// it had.
    ///
    /// # Errors
    ///
    /// What reading the store fails with.
    pub fn follow(&self, moved: &Moved, others: &dyn Others) -> io::Result<()> {
        let Moved { from, to, joins } = moved;
        let Some(from) = self.place.name_of(from) else { return Ok(()) };
        let Some(folder) = self.folder()? else { return Ok(()) };
        for (id, rest) in self.beneath(&from) {
            let path = format!("{to}{rest}");
            let other = match others.store_of(&path) {
                Ok(other) => other,
                Err(why) => {
                    // They stay for when it comes back.
                    report(&format!("the versions of {path} stay behind: {why}"));
                    continue;
                }
            };
            let Some(name) = other.place.name_of(&path) else { continue };
            if *joins && other.has(&name) {
                continue;
            }
            let identity = identity_at(&path);
            let named = Named { name: &name, identity, by_content: false };
            if other.place.store == self.place.store {
                self.rename(&folder, &id, named);
                continue;
            }
            match other.adopt((self, &folder), &id, named, others.percent()) {
                Ok(()) => {
                    let turn = self.turn(&id);
                    let _turn = lock(&turn);
                    if let Err(why) = self.remove(&folder, &id) {
                        report(&format!("{}/{id}: {why}", self.place.store));
                        self.read_again(&folder, &id);
                    }
                }
                Err(why) => report(&format!("the versions of {path} stay behind: {why}")),
            }
        }
        Ok(())
    }

    fn has(&self, name: &str) -> bool {
        // One that was never looked through is asked, too.
        self.folder().is_ok_and(|folder| folder.is_some()) && self.table().paths.contains_key(name)
    }

    /// Takes that the document `id` is `named` so now.
    fn rename(&self, folder: &Dir, id: &str, named: Named<'_>) {
        let turn = self.turn(id);
        let mut lost = Vec::new();
        {
            let _turn = lock(&turn);
            let renamed = folder.dir_at(id).and_then(|at| {
                let Some(index) = self.list_of(&at, id)? else { return Ok(()) };
                let identity = named.identity.or(index.identity);
                let index = Index { path: named.name.into(), away: false, identity, ..index };
                // In memory all the same: it is where it is now, and is found
                // there by which file it is if this cannot be written.
                lost = self.put(id, index.clone());
                self.write_index(&at, &index)
            });
            if let Err(why) = renamed {
                report(&format!("{}/{id}: {why}", self.place.store));
            }
        }
        self.write_down(folder, &lost);
    }

    /// Takes in the document `id` of the store `from`, whose folder is `theirs`,
    /// with its versions: it is on this drive now, `named` so. The newest
    /// come first, and the turn is free after each, so that something can be
    /// kept meanwhile. If something was, before this began, there is a
    /// document for that file already, and the versions join its own. They get
    /// no more room than those that are kept here; `percent` is as in
    /// [`Asks`].
    fn adopt(
        &self,
        (from, theirs): (&Store, &Dir),
        id: &str,
        named: Named<'_>,
        percent: u32,
    ) -> io::Result<()> {
        let theirs = theirs.dir_at(id)?;
        let source = {
            let turn = from.turn(id);
            let _turn = lock(&turn);
            from.list_of(&theirs, id)?
        };
        let Some(source) = source else { return Ok(()) };
        let folder = self.folder()?.ok_or_else(|| error(libc::ENOENT))?;
        let there = {
            let table = self.table();
            let there = table.paths.get(named.name).cloned();
            let is_it = |id: &Id| {
                let of = table.documents.get(id).and_then(|index| index.identity);
                of.is_some() && of == named.identity
            };
            there.filter(is_it)
        };
        let id = there.as_deref().unwrap_or(id);
        let turn = self.turn(id);
        let with = |change: &dyn Fn(&Dir, &mut Index) -> io::Result<BTreeSet<u64>>| {
            let _turn = lock(&turn);
            let done = self.enter(&folder, id).and_then(|at| {
                let known = self.list_of(&at, id)?;
                let mut index = known.unwrap_or_else(|| Index::new(named.name.into(), None));
                let goes = change(&at, &mut index)?;
                self.write_index(&at, &index)?;
                self.remove_files(&at, &goes);
                Ok(self.put(id, index))
            });
            done.inspect_err(|_| self.read_again(&folder, id))
        };
        let lost = with(&|at, index| {
            named.name.clone_into(&mut index.path);
            (index.away, index.identity) = (false, named.identity);
            let goes = self.make_way(at, index, &source)?;
            // What is kept from now on is later than all that comes.
            index.last = index.last.max(source.last);
            Ok(goes)
        })?;
        self.write_down(&folder, &lost);
        for row in source.rows.iter().rev() {
            let there = self.table().documents.get(id).cloned();
            let has_room =
                |index: &Index| index.row(row.number).is_some() || thin::has_room(&index.rows, row);
            // The older ones would be the first to go.
            if !there.is_none_or(|index| has_room(&index)) {
                break;
            }
            with(&|at, index| {
                if index.row(row.number).is_some() {
                    return Ok(BTreeSet::new());
                }
                let version = match theirs.open_at(row.number.to_string(), false) {
                    // It was thinned out meanwhile.
                    Err(why) if is_missing(&why) => return Ok(BTreeSet::new()),
                    version => File::from(version?),
                };
                let number = row.number.to_string();
                if System.facts(at, &number)?.is_some() {
                    // It is listed no more. An older list, which has it still,
                    // is not to come back.
                    self.disk.sync_folder(at)?;
                    self.disk.remove(at, &number)?;
                }
                let part = names::part(&number, MARK, System.random());
                let copied = self
                    .copy_as(at, &version, &part, row.size)
                    .and_then(|_| self.disk.rename(at, &part, &number))
                    .and_then(|()| self.disk.sync_folder(at));
                if let Err(why) = copied {
                    let _ = self.disk.remove(at, &part);
                    return Err(why);
                }
                let next = index.rows.partition_point(|there| there.number < row.number);
                index.rows.insert(next, row.clone());
                Ok(BTreeSet::new())
            })?;
        }
        let most = self.most(&folder, percent);
        let keepers: HashSet<&Keeper> = source.rows.iter().map(|row| &row.by).collect();
        keepers.into_iter().for_each(|by| self.make_room(&folder, by, most, None));
        Ok(())
    }

    /// Gives the versions in `index`, whose files are in `at`, higher numbers
    /// than all of `source` where both have a number: without a clock each
    /// drive begins at the first. They were kept once the document was here,
    /// so after all of `source`. Gives the numbers that go.
    fn make_way(&self, at: &Dir, index: &mut Index, source: &Index) -> io::Result<BTreeSet<u64>> {
        // One that came with an earlier try is there already.
        let came = |row: &Row| {
            let other = source.row(row.number);
            other.is_some_and(|other| {
                (row.moment, row.size, &row.by) == (other.moment, other.size, &other.by)
            })
        };
        let is_taken = |row: &Row| source.row(row.number).is_some() && !came(row);
        let mut goes = BTreeSet::new();
        if !index.rows.iter().any(is_taken) {
            return Ok(goes);
        }
        let mut last = index.last.max(source.last);
        for row in index.rows.iter_mut().filter(|row| !came(row)) {
            let version = File::from(at.open_at(row.number.to_string(), false)?);
            let part = names::part(&row.number.to_string(), MARK, System.random());
            let copied = self.copy_as(at, &version, &part, row.size);
            let named = copied.and_then(|_| self.name_part(at, &part, last + 1));
            last = named.inspect_err(|_| _ = self.disk.remove(at, &part))?;
            goes.insert(std::mem::replace(&mut row.number, last));
        }
        index.rows.sort_by_key(|row| row.number);
        index.last = last;
        Ok(goes)
    }

    /// Notes the documents that the job `job` may delete for good: those of
    /// which `is_going` is true, by their paths.
    ///
    /// # Errors
    ///
    /// What reading the store fails with.
    pub fn goes(&self, job: u64, is_going: impl Fn(&str) -> bool) -> io::Result<()> {
        if self.folder()?.is_none() {
            return Ok(());
        }
        let mut table = self.table();
        let going = table.paths.iter().filter(|(name, _)| is_going(&self.place.path_of(name)));
        let going: Vec<Id> = going.map(|(_, id)| id.clone()).collect();
        if !going.is_empty() {
            table.going.insert(job, going);
        }
        Ok(())
    }

    /// Takes that the job `job` ended: the versions of what it deleted go.
    ///
    /// # Errors
    ///
    /// What reading the store fails with.
    pub fn went(&self, job: u64, others: &dyn Others) -> io::Result<()> {
        let Some(going) = self.table().going.remove(&job) else { return Ok(()) };
        let Some(folder) = self.folder()? else { return Ok(()) };
        for id in going {
            let turn = self.turn(&id);
            let _turn = lock(&turn);
            let Some(index) = self.table().documents.get(&id).cloned() else { continue };
            // Not if its drive went away, or if something is there again.
            if index.away || !self.is_gone(&index.path, others)? {
                continue;
            }
            if let Err(why) = self.remove(&folder, &id) {
                report(&format!("{}/{id}: {why}", self.place.store));
                self.read_again(&folder, &id);
            }
        }
        Ok(())
    }

    /// Whether the file at the place `name` is gone, and not its whole
    /// drive.
    fn is_gone(&self, name: &str, others: &dyn Others) -> io::Result<bool> {
        if self.is_there(name)? {
            return Ok(false);
        }
        let path = self.place.path_of(name);
        let mut at = path.as_str();
        while let Some((above, _)) = split(at) {
            if reach(&System, above).is_ok() {
                return others.is_on(above, &self.place);
            }
            at = above;
        }
        Ok(false)
    }
}

/// What a store has to know of the others.
pub trait Others {
    /// The store for the file at `path`, made if there is none.
    ///
    /// # Errors
    ///
    /// Why there is none.
    fn store_of(&self, path: &str) -> io::Result<Arc<Store>>;

    /// Whether the folder at `folder` is on the drive of the store at
    /// `place`.
    ///
    /// # Errors
    ///
    /// What looking fails with.
    fn is_on(&self, folder: &str, place: &Place) -> io::Result<bool>;

    /// How much of a drive the versions of one app may take, in percent.
    fn percent(&self) -> u32;
}

/// Takes those of `rows` out that go for their age or for the room of their
/// document, of `size` bytes, and gives their numbers. For the room those of
/// `by`, who keeps one more, go first.
fn thinned(rows: &mut Vec<Row>, size: u64, now: Option<i64>, by: &Keeper) -> BTreeSet<u64> {
    let mut goes = now.map_or_default(|now| thin::by_age(rows, now));
    rows.retain(|row| !goes.contains(&row.number));
    let too_much = thin::by_room(rows, thin::most(rows, size), by);
    rows.retain(|row| !too_much.contains(&row.number));
    goes.extend(too_much);
    goes
}

/// Whether `name` can be that of a document's folder.
fn is_id(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `name` can be that of a version.
fn is_version(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit())
}

/// What the document's folder `at` says; none if it says nothing.
fn read_index(at: &Dir) -> io::Result<Option<Index>> {
    match at.read(INDEX, INDEX_MAX) {
        Err(why) if is_missing(&why) => Ok(None),
        text => Index::read(&text.map_err(as_odd)?.0).map(Some),
    }
}

/// The names in the document's folder `at`.
///
/// # Errors
///
/// `InvalidData` when there are more than of any document, and what reading
/// them fails with.
fn names_in(at: &Dir) -> io::Result<Vec<String>> {
    let (mut all, mut names) = (Vec::new(), at.names_iter()?);
    while let Some(name) = names.read()? {
        if all.len() == FILES_MAX {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "it has too many files"));
        }
        all.extend(name.into_string());
    }
    Ok(all)
}

/// Which file `name` in `folder` is; none if the drive does not say.
///
/// # Errors
///
/// What looking fails with.
pub fn identity(folder: &Dir, name: &str) -> io::Result<Option<Identity>> {
    let Some(facts) = System.facts(folder, name)? else { return Ok(None) };
    let made = match folder.made_at(name) {
        Ok(Some(made)) if facts.kind == Kind::File => made,
        _ => return Ok(None),
    };
    let since = made.duration_since(std::time::SystemTime::UNIX_EPOCH).unwrap_or_default();
    let seconds = i64::try_from(since.as_secs()).unwrap_or(i64::MAX);
    let made = Moment(seconds, since.subsec_nanos());
    // One that was made when time began has no time.
    Ok((made != Moment::default()).then_some(Identity { number: facts.seen.ino, made }))
}

fn identity_at(path: &str) -> Option<Identity> {
    let (folder, name) = split(path)?;
    reach(&System, folder).and_then(|folder| identity(&folder, name)).ok().flatten()
}

/// The time in seconds from 1970, whoever set the clock.
fn seconds() -> i64 {
    let now = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default();
    i64::try_from(now.as_secs()).unwrap_or(i64::MAX)
}

/// The time of the last change of a file that is as `seen`, if it says that
/// there was none since.
fn settled(seen: &Seen) -> Option<Moment> {
    (seconds() - seen.changed.0 >= SETTLED).then_some(seen.changed)
}

/// Whether two files of one size hold the same.
fn is_same(one: &File, other: &File) -> io::Result<bool> {
    let (mut here, mut there) = (vec![0; PIECE], vec![0; PIECE]);
    let mut at = 0;
    loop {
        let read = fill(one, at, &mut here)?;
        if fill(other, at, &mut there)? != read || here[..read] != there[..read] {
            return Ok(false);
        }
        if read < PIECE {
            return Ok(true);
        }
        at += read as u64;
    }
}

/// Reads as much of `file` at `at` as there is, up to all of `to`.
fn fill(file: &File, at: u64, to: &mut [u8]) -> io::Result<usize> {
    let mut read = 0;
    while read < to.len() {
        match System.read(file, at + read as u64, &mut to[read..])? {
            0 => break,
            more => read += more,
        }
    }
    Ok(read)
}

#[cfg(test)]
pub(crate) mod tests;
