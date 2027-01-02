// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/documents`, the folder in which an app finds the files it was handed
//! (ADR 1225): the file with the app's number 7 is `/documents/7/NAME`.
//!
//! Each run of an app has a [`Tree`] of its own, which has nothing of any
//! other app. Whatever the app does there is done by docd with the person's
//! rights, so all that keeps an app from the person's other files is here:
//!
//! - What it reaches is looked up in its [`Hands`] at each step, by the
//!   number at the top of the way to it. A file that was taken back is out of
//!   reach at once, also where the app has it open.
//! - The way to a file goes through folders alone, one part at a time, and
//!   never through a link ([`reach`]). A link in a folder that the app was
//!   handed can be read, but none can be made there: it could lead a program
//!   of the person's elsewhere.
//! - A folder does not show what programs keep for themselves in the
//!   person's home, `~/.ssh` or `~/.config`, unless the person chose that
//!   very folder, and never docd's own ([`Common::is_hidden`]).
//! - What the desktop runs or goes by it may read and not change, wherever
//!   the person keeps that ([`Guarded`]).
//! - It sees no pipe, socket or device, sets no set-ID bit, and gives no file
//!   to anybody else. There are no extended attributes: what a file has of
//!   them stays when it is saved, and with it where it came from.
//!
//! An app that was handed one file and not its folder still saves as programs
//! do: it makes another file beside it and renames that one over it. The
//! other file is in docd's own folder until then ([`save`]).

mod nodes;
mod save;
mod serve;

#[cfg(test)]
pub(crate) use self::save::saving;
pub(crate) use self::save::{copy, is_new, write_over};
pub use self::save::{remove_copies, remove_copy, tidy};
pub use self::serve::serve;

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, FileTimes, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use file_job::files::{Facts, Files, Held, Kind, reach, way_of_app};
use file_job::system::System;
use file_job::why::error;
use file_work::plan::Moment;
use file_work::versions::is_store;
use file_work::{is_in, join, split};
use folder_server::{Changes, FileAttr, FileType, Listed, TimeOrNow, Who, dated, folder};
use sysapi::dir::{Dir, c_name};
use sysapi::fs::Time;

use self::nodes::{Is, Nodes, OnDisk};
use crate::drafts::Drafts;
use crate::guarded::Guarded;
use crate::hands::{Changing, Entry, Hands, number};
use crate::in_place::Runners;
use crate::recent::Recents;
use crate::versions::disk::{Direct, Disk};
use crate::who::App;

/// The most bytes one read gives.
const READ_MAX: usize = 1 << 20;

/// How many files an app has open here at the most, and how many it makes
/// beside those it was handed.
const OPEN_MAX: usize = 1_000;

/// What the folder of a copy that docd made for an app is called, before its
/// number.
pub const COPY: &str = "copy-";

/// The folder in docd's own where the runs of apps have one each.
pub const RUNS: &str = "runs";

/// The folder in docd's own where the copies are.
pub const COPIES: &str = "copies";

/// Where a node is on the disk.
struct Place {
    /// The number of the file or folder that was handed over.
    number: u64,
    entry: Entry,
    /// The folder, open.
    folder: Dir,
    /// Its name there.
    name: String,
    /// The path.
    path: String,
    /// Whether it is a file that the app made beside the one it was handed.
    made: bool,
}

/// A file that the app has open.
struct Open {
    ino: u64,
    /// The number of what it belongs to.
    number: u64,
    write: bool,
    file: File,
    /// Its path when it was opened, and the last move that docd had made for
    /// an app then ([`Hands::went_to`]). A file that the app makes beside the
    /// one it was handed has no path.
    path: String,
    since: u64,
}

/// What is the same for all runs.
#[derive(Clone, Debug)]
pub struct Common {
    /// What the apps have.
    pub hands: Hands,
    /// The files used lately.
    pub recents: Recents,
    /// What was never saved.
    pub drafts: Drafts,
    /// The person's home.
    pub home: String,
    /// Docd's own folder in it, which no app is ever shown.
    pub state: String,
    /// The time on the wall.
    pub now: fn() -> Moment,
    /// The runners of the apps that run, which put folders into their views.
    pub runners: Runners,
}

impl Common {
    /// Whether what is at `path` in the folder at `chosen`, which the person
    /// gave an app, is kept from the app.
    #[must_use]
    pub fn is_hidden(&self, chosen: &Entry, path: &str) -> bool {
        let Common { home, state, .. } = self;
        if chosen.copy && is_in(path, &chosen.place) {
            return false;
        }
        if is_in(path, state) || is_store(path, home) {
            return true;
        }
        // What is at the top of the home with a full stop before its name.
        let Some(beneath) =
            path.strip_prefix(home.as_str()).and_then(|rest| rest.strip_prefix('/'))
        else {
            return false;
        };
        let top = beneath.split('/').next().unwrap_or_default();
        top.starts_with('.') && !is_in(&chosen.place, &join(home, top))
    }
}

/// The `/documents` of one run of an app.
pub struct Tree {
    common: Common,
    app: App,
    /// What it changes in no folder that it was handed.
    guarded: Guarded,
    /// The folder for what the app makes beside its files. It goes with the
    /// tree.
    store: PathBuf,
    /// What is there: by the number it is beside and its name, the number it
    /// has in the store.
    made: BTreeMap<(u64, String), u64>,
    made_last: u64,
    nodes: Nodes,
    opens: HashMap<u64, Open>,
    opened_last: u64,
    /// Does what puts a saved file on the disk.
    disk: Arc<dyn Disk>,
}

/// What an app gets for what it may not do.
fn denied() -> io::Error {
    error(libc::EACCES)
}

/// What it gets for what nobody can do here.
fn never() -> io::Error {
    error(libc::EPERM)
}

fn missing() -> io::Error {
    error(libc::ENOENT)
}

impl Tree {
    /// That of the run `app`, which begins with it. The folder `store` is
    /// its own, and is made. Nodes are numbered after `after`.
    ///
    /// # Errors
    ///
    /// When the folder cannot be made.
    pub fn new(common: Common, app: App, store: PathBuf, after: u64) -> io::Result<Tree> {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&store)?;
        common.hands.begins(&app);
        let guarded = Guarded::of(&common.home, &common.state);
        Ok(Tree {
            common,
            app,
            guarded,
            store,
            made: BTreeMap::new(),
            made_last: 0,
            nodes: Nodes::new(after),
            opens: HashMap::new(),
            opened_last: 0,
            disk: Arc::new(Direct),
        })
    }

    // Where things are.

    /// The file or folder that was handed over with `number`, if it still is.
    fn entry(&self, number: u64) -> io::Result<Entry> {
        self.common.hands.entry(&self.app.key, number).ok_or_else(denied)
    }

    /// Where the node `ino` is on the disk: none for the folders that are
    /// only here.
    fn place(&self, ino: u64) -> io::Result<Option<Place>> {
        match self.nodes.is(ino) {
            None | Some(Is::Gone) => Err(error(libc::ESTALE)),
            Some(Is::Root | Is::Number(_)) => Ok(None),
            Some(Is::Real | Is::Made(_)) => {
                let (parent, name) = self.nodes.at(ino).ok_or_else(missing)?;
                self.place_in(parent, name).map(Some)
            }
        }
    }

    /// Where `name` in the node `parent` is on the disk, or would be if it
    /// was there. Every way of an app to a file leads through here.
    fn place_in(&self, parent: u64, name: &str) -> io::Result<Place> {
        c_name(name)?;
        // Up to the number, by the names on the way.
        let mut names = vec![name];
        let mut at = parent;
        let number = loop {
            match self.nodes.is(at) {
                Some(Is::Number(number)) => break *number,
                Some(Is::Real) => {
                    let (above, name) = self.nodes.at(at).ok_or_else(missing)?;
                    names.push(name);
                    at = above;
                }
                Some(Is::Root) => return Err(denied()),
                Some(Is::Made(_)) => return Err(error(libc::ENOTDIR)),
                Some(Is::Gone) | None => return Err(error(libc::ESTALE)),
            }
        };
        let entry = self.entry(number)?;
        let first = names.pop().unwrap_or_default();
        let Some(mut entry) = entry.of(first) else {
            let made = self.made.get(&(number, first.to_owned())).ok_or_else(missing)?;
            if !names.is_empty() {
                return Err(error(libc::ENOTDIR));
            }
            let folder = Dir::open(self.store.to_str().ok_or_else(missing)?)?;
            let (name, path) = (made.to_string(), String::new());
            return Ok(Place { number, entry, folder, name, path, made: true });
        };
        let path = names.iter().rev().fold(entry.place.clone(), |path, name| join(&path, name));
        if self.common.is_hidden(&entry, &path) {
            return Err(missing());
        }
        entry.change = entry.change && !self.guarded.keeps(&entry.place, &path);
        let (folder, name) = way_of_app(&System, &path, &self.common.home)?;
        let name = name.to_owned();
        Ok(Place { number, entry, folder, name, path, made: false })
    }

    /// As [`Tree::place_in`], for one who changes what is there.
    fn place_to_change(&self, parent: u64, name: &str) -> io::Result<Place> {
        let place = self.place_in(parent, name)?;
        if place.entry.change { Ok(place) } else { Err(denied()) }
    }

    /// As [`Tree::place_to_change`], for one who takes the name away or
    /// gives it to something else.
    fn place_to_move(&self, parent: u64, name: &str) -> io::Result<Place> {
        let place = self.place_to_change(parent, name)?;
        let is_held = !place.made && self.guarded.holds(&place.entry.place, &place.path);
        if is_held { Err(denied()) } else { Ok(place) }
    }

    /// What the app is told of a file with `facts`: that nobody may change
    /// what it may not.
    fn attr_of(ino: u64, facts: &Facts, change: bool) -> FileAttr {
        let may = if change { 0o777 } else { 0o555 };
        FileAttr {
            ino,
            size: facts.seen.size,
            blocks: facts.held / 512,
            atime: time(facts.accessed),
            mtime: time(facts.seen.modified),
            ctime: time(facts.seen.changed),
            kind: kind(facts.kind),
            perm: (facts.mode & may) as u16,
            nlink: u32::try_from(facts.links).unwrap_or(u32::MAX),
            ..folder(person(), 0)
        }
    }

    /// What it is told of a folder that is only here.
    fn folder_attr(ino: u64, change: bool, at: Moment) -> FileAttr {
        let mode = if change { 0o700 } else { 0o500 };
        FileAttr { ino, ..dated(folder(person(), mode), time(at)) }
    }

    /// Holds off a move of what the node `ino` is in as long as what it
    /// gives is held, so that the file is not elsewhere before it is changed.
    fn changing(&self, ino: u64) -> io::Result<Option<Changing>> {
        let mut at = ino;
        loop {
            match self.nodes.is(at) {
                Some(Is::Number(number)) => {
                    return self.common.hands.change(&self.app.key, *number).map(Some);
                }
                Some(Is::Real) => at = self.nodes.at(at).ok_or_else(missing)?.0,
                // The app's own business, or an error that comes next.
                _ => return Ok(None),
            }
        }
    }

    // Looking.

    /// What `name` in the folder `parent` is. The kernel has its node once
    /// more from then on.
    ///
    /// # Errors
    ///
    /// ENOENT when it is not there for this app.
    pub fn look(&mut self, parent: u64, name: &str) -> io::Result<FileAttr> {
        if self.nodes.is(parent) == Some(&Is::Root) {
            let number = number(name).ok_or_else(missing)?;
            let entry = self.common.hands.sees(self.app.run, number).ok_or_else(missing)?;
            let ino = self.nodes.find(parent, name, Is::Number(number), Kind::Folder, None);
            return Ok(Self::folder_attr(ino, entry.change && !entry.folder, entry.used));
        }
        let place = self.place_in(parent, name)?;
        let facts = self::facts(&place)?;
        let is = if place.made { Is::Made(number(&place.name).unwrap_or(0)) } else { Is::Real };
        let ino = self.nodes.find(parent, name, is, facts.kind, Some(facts.id()));
        Ok(Self::attr_of(ino, &facts, place.entry.change))
    }

    /// Takes that the kernel gave a node back `times` times.
    pub fn forget(&mut self, ino: u64, times: u64) {
        self.nodes.forget(ino, times);
    }

    /// What the node `ino` is.
    ///
    /// # Errors
    ///
    /// ESTALE when nothing is there any more, and what looking fails with.
    pub fn attr(&self, ino: u64) -> io::Result<FileAttr> {
        match self.nodes.is(ino) {
            Some(Is::Root) => Ok(Self::folder_attr(ino, false, Moment::default())),
            Some(Is::Number(number)) => {
                let entry = self.entry(*number)?;
                Ok(Self::folder_attr(ino, entry.change && !entry.folder, entry.used))
            }
            Some(Is::Gone) => self.attr_of_open(ino),
            _ => {
                let is = self.place(ino).and_then(|place| {
                    let place = place.ok_or_else(missing)?;
                    Ok((facts(&place)?, place.entry.change))
                });
                match is {
                    // It has another name since.
                    Err(why) if why.raw_os_error() == Some(libc::ENOENT) => {
                        self.attr_of_open(ino).map_err(|_| why)
                    }
                    is => is.map(|(facts, change)| Self::attr_of(ino, &facts, change)),
                }
            }
        }
    }

    /// What the node `ino` is that lost its name, for whoever has it open.
    fn attr_of_open(&self, ino: u64) -> io::Result<FileAttr> {
        let open = self.opens.values().find(|open| open.ino == ino);
        let open = open.ok_or_else(|| error(libc::ESTALE))?;
        let change = self.entry(open.number)?.change;
        Ok(Self::attr_of(ino, &System.facts_of(Held::File(&open.file))?, change))
    }

    /// Where the link `ino` leads.
    ///
    /// # Errors
    ///
    /// EINVAL when it is no link.
    pub fn target(&self, ino: u64) -> io::Result<String> {
        let place = self.place(ino)?.ok_or_else(|| error(libc::EINVAL))?;
        System.target(&place.folder, &place.name)
    }

    /// What is in the folder `ino`.
    ///
    /// # Errors
    ///
    /// What reading it fails with.
    pub fn list(&self, ino: u64) -> io::Result<Vec<Listed>> {
        let listed = |name: String, is| Listed { name: name.into(), kind: kind(is) };
        match self.nodes.is(ino) {
            Some(Is::Root) => {
                let seen = self.common.hands.seen(self.app.run).into_iter();
                Ok(seen.map(|number| listed(number.to_string(), Kind::Folder)).collect())
            }
            Some(&Is::Number(number)) => {
                let entry = self.entry(number)?;
                let handed = |name: &str| {
                    let facts = facts(&self.place_in(ino, name).ok()?).ok()?;
                    Some(listed(name.to_owned(), facts.kind))
                };
                let along = entry.along.iter().map(String::as_str);
                let handed = std::iter::once(entry.name()).chain(along).filter_map(handed);
                let made = self.made.range((number, String::new())..(number + 1, String::new()));
                let made = made.map(|((_, name), _)| listed(name.clone(), Kind::File));
                Ok(handed.chain(made).collect())
            }
            _ => {
                let place = self.place(ino)?.ok_or_else(missing)?;
                let folder = System.enter(&place.folder, &place.name)?;
                let shown = |(name, kind): (String, Option<Kind>)| {
                    let kind = match kind {
                        Some(kind) => kind,
                        None => System.facts(&folder, &name).ok()??.kind,
                    };
                    let path = join(&place.path, &name);
                    let is_shown =
                        kind != Kind::Special && !self.common.is_hidden(&place.entry, &path);
                    is_shown.then(|| listed(name, kind))
                };
                Ok(System.kinds(&folder)?.into_iter().filter_map(shown).collect())
            }
        }
    }

    /// The room on the drive of the person's home. A program asks for that of
    /// `/documents`, and what it was handed can be on several.
    ///
    /// # Errors
    ///
    /// None in practice.
    pub fn room(&self) -> io::Result<libc::statvfs> {
        Dir::open(&self.common.home)?.statvfs()
    }

    // Open files.

    /// Opens the file `ino`, and gives the number it has while it is open.
    ///
    /// # Errors
    ///
    /// EACCES to write to one that the app may only read, and what opening it
    /// fails with.
    pub fn open(&mut self, ino: u64, write: bool) -> io::Result<u64> {
        let place = self.place(ino)?.ok_or_else(|| error(libc::EISDIR))?;
        if write && !place.entry.change {
            return Err(denied());
        }
        let since = self.common.hands.last_move();
        let file = open_file(&place.folder, &place.name, write)?;
        self.opened(Open { ino, number: place.number, write, file, path: place.path, since })
    }

    fn opened(&mut self, open: Open) -> io::Result<u64> {
        if self.opens.len() >= OPEN_MAX {
            return Err(error(libc::EMFILE));
        }
        self.opened_last += 1;
        self.opens.insert(self.opened_last, open);
        Ok(self.opened_last)
    }

    /// The open file `number`, if the app still has it in its hands, and may
    /// change it if it is to `write`. One that the app had moved is opened
    /// where it is now: on another drive it is another file.
    fn is_open(&mut self, number: u64, write: bool) -> io::Result<&Open> {
        let open = self.opens.get(&number).ok_or_else(|| error(libc::EBADF))?;
        let entry = self.entry(open.number)?;
        if write && !open.write {
            return Err(error(libc::EBADF));
        }
        if write && !entry.change {
            return Err(denied());
        }
        let hands = &self.common.hands;
        let (now, went) = (hands.last_move(), hands.went_to(&open.path, open.since));
        let open = self.opens.get_mut(&number).ok_or_else(|| error(libc::EBADF))?;
        let Some(path) = went else { return Ok(open) };
        let is_its = if entry.folder { is_in(&path, &entry.place) } else { path == entry.place };
        let again = split(&path).filter(|_| is_its).and_then(|(folder, name)| {
            let folder = reach(&System, folder).ok()?;
            open_file(&folder, name, open.write).ok()
        });
        match again {
            Some(file) => (open.file, open.path, open.since) = (file, path, now),
            // What is written to a file without a name is lost.
            None if write && System.facts_of(Held::File(&open.file))?.links == 0 => {
                return Err(error(libc::ESTALE));
            }
            None => {}
        }
        Ok(open)
    }

    /// Reads up to `size` bytes of the open file at `at`.
    ///
    /// # Errors
    ///
    /// EACCES once the file was taken back, and what reading fails with.
    pub fn read(&mut self, number: u64, at: u64, size: usize) -> io::Result<Vec<u8>> {
        let open = self.is_open(number, false)?;
        let mut bytes = vec![0; size.min(READ_MAX)];
        let mut read = 0;
        while read < bytes.len() {
            match System.read(&open.file, at + read as u64, &mut bytes[read..])? {
                0 => break,
                more => read += more,
            }
        }
        bytes.truncate(read);
        Ok(bytes)
    }

    /// Writes `bytes` to the open file at `at`.
    ///
    /// # Errors
    ///
    /// As [`Tree::read`]'s, and EBUSY while the app has it moved to another
    /// drive.
    pub fn write(&mut self, number: u64, at: u64, bytes: &[u8]) -> io::Result<()> {
        let ino = self.opens.get(&number).map_or(0, |open| open.ino);
        let _changing = self.changing(ino)?;
        System.write(&self.is_open(number, true)?.file, at, bytes)
    }

    /// Has what was written to the open file on the disk.
    ///
    /// # Errors
    ///
    /// As [`Tree::read`]'s.
    pub fn sync(&mut self, number: u64) -> io::Result<()> {
        self.is_open(number, false)?.file.sync_all()
    }

    /// Closes the open file.
    pub fn close(&mut self, number: u64) {
        self.opens.remove(&number);
    }

    // Changes.

    /// Makes the file `name` in the folder `parent`, and opens it to write.
    ///
    /// # Errors
    ///
    /// EEXIST when something has the name, EACCES where the app may change
    /// nothing, and what making it fails with.
    pub fn create(&mut self, parent: u64, name: &str, mode: u32) -> io::Result<(FileAttr, u64)> {
        let mode = mode & 0o777;
        let beside = match self.nodes.is(parent) {
            Some(&Is::Number(number)) => Some((number, self.entry(number)?)),
            _ => None,
        };
        if let Some((number, entry)) = &beside
            && entry.of(name).is_none()
        {
            if !entry.change || entry.folder {
                return Err(denied());
            }
            return self.make_beside(parent, *number, name, mode);
        }
        let _changing = self.changing(parent)?;
        let place = self.place_to_change(parent, name)?;
        let since = self.common.hands.last_move();
        let file = System.create(&place.folder, &place.name, mode)?;
        save::is_new(&self.app, &file);
        if beside.is_some() {
            // Not each file that is made in a folder.
            let path = std::slice::from_ref(&place.path);
            self.common.recents.used(path, Some(&self.app.key.id), (self.common.now)());
        }
        let Place { number, path, .. } = place;
        self.has_made(parent, name, Open { ino: 0, number, write: true, file, path, since })
    }

    /// Makes a file beside the one with `number`, in docd's own folder.
    fn make_beside(
        &mut self,
        parent: u64,
        number: u64,
        name: &str,
        mode: u32,
    ) -> io::Result<(FileAttr, u64)> {
        c_name(name)?;
        let key = (number, name.to_owned());
        if self.made.contains_key(&key) {
            return Err(error(libc::EEXIST));
        }
        if self.made.len() >= OPEN_MAX {
            return Err(error(libc::ENOSPC));
        }
        let store = Dir::open(self.store.to_str().ok_or_else(missing)?)?;
        self.made_last += 1;
        // The app has to open it again though it takes its own rights away.
        let file = System.create(&store, &self.made_last.to_string(), mode | 0o600)?;
        self.made.insert(key, self.made_last);
        let path = String::new();
        self.has_made(parent, name, Open { ino: 0, number, write: true, file, path, since: 0 })
    }

    /// Takes that `name` in `parent` was made and is open.
    fn has_made(&mut self, parent: u64, name: &str, open: Open) -> io::Result<(FileAttr, u64)> {
        let attr = self.look(parent, name)?;
        let opened = self.opened(Open { ino: attr.ino, ..open });
        let opened = opened.inspect_err(|_| self.nodes.forget(attr.ino, 1))?;
        Ok((attr, opened))
    }

    /// Makes the folder `name` in the folder `parent`.
    ///
    /// # Errors
    ///
    /// As [`Tree::create`]'s.
    pub fn make_folder(&mut self, parent: u64, name: &str, mode: u32) -> io::Result<FileAttr> {
        // Beside a file that was handed over there is room for files alone.
        if !matches!(self.nodes.is(parent), Some(Is::Real)) {
            return Err(denied());
        }
        let place = self.place_to_change(parent, name)?;
        System.make_folder(&place.folder, &place.name, mode & 0o777)?;
        self.look(parent, name)
    }

    /// Removes the file, link or empty folder `name` from `parent`.
    ///
    /// # Errors
    ///
    /// EACCES where the app may change nothing, EPERM for the folder itself
    /// that it was handed, and what removing it fails with.
    pub fn remove(&mut self, parent: u64, name: &str, folder: bool) -> io::Result<()> {
        let _changing = self.changing(parent)?;
        let place = self.place_to_move(parent, name)?;
        if folder {
            if matches!(self.nodes.is(parent), Some(Is::Number(_))) {
                return Err(never());
            }
            System.remove_folder(&place.folder, &place.name)?;
        } else {
            facts(&place)?;
            System.remove(&place.folder, &place.name)?;
        }
        if place.made {
            self.made.remove(&(place.number, name.to_owned()));
        }
        self.nodes.leave(parent, name);
        Ok(())
    }

    /// Renames `from`, a name in a folder, to `to`. What has that name is
    /// replaced if `replace` says so.
    ///
    /// # Errors
    ///
    /// EXDEV from one thing that was handed over to another, EPERM for that
    /// thing itself, EEXIST for a name that is taken and not to be replaced,
    /// and what renaming fails with.
    pub fn rename(&mut self, from: (u64, &str), to: (u64, &str), replace: bool) -> io::Result<()> {
        // Both are of one thing in its hands, or it is refused.
        let _changing = self.changing(to.0)?;
        let source = self.place_to_move(from.0, from.1)?;
        let facts = self::facts(&source)?;
        let is_beside = matches!(self.nodes.is(to.0), Some(Is::Number(_)));
        if !source.made {
            // The person's own file does not go away by being given another
            // name in a folder that is only here.
            if matches!(self.nodes.is(from.0), Some(Is::Number(_))) {
                return Err(never());
            }
            if is_beside {
                return Err(error(libc::EXDEV));
            }
            let target = self.place_to_move(to.0, to.1)?;
            if target.number != source.number {
                return Err(error(libc::EXDEV));
            }
            if from == to {
                return Ok(());
            }
            if replace {
                source.folder.move_to(&source.name, &target.folder, &target.name)?;
            } else {
                System.rename(&source.folder, &source.name, &target.folder, &target.name)?;
            }
            self.nodes.go(from, to, Is::Real, id_at(&target).or(Some(facts.id())));
            return Ok(());
        }
        if self.nodes.is(to.0) != Some(&Is::Number(source.number)) {
            return Err(error(libc::EXDEV));
        }
        if from == to {
            return Ok(());
        }
        let made = self.made.get(&(source.number, from.1.to_owned())).copied();
        let made = made.ok_or_else(missing)?;
        if to.1 == source.entry.name() {
            let target = self.place_to_change(to.0, to.1)?;
            self.save(&source, &facts, &target, replace)?;
            self.made.remove(&(source.number, from.1.to_owned()));
            let _ = System.remove(&source.folder, &source.name);
            if let Some(ino) = self.nodes.go(from, to, Is::Real, id_at(&target)) {
                self.open_again(ino, &target);
            }
            return Ok(());
        }
        c_name(to.1)?;
        if source.entry.of(to.1).is_some() {
            return Err(denied());
        }
        let new = (source.number, to.1.to_owned());
        if let Some(old) = self.made.get(&new).copied() {
            if !replace {
                return Err(error(libc::EEXIST));
            }
            System.remove(&source.folder, &old.to_string())?;
        }
        self.made.remove(&(source.number, from.1.to_owned()));
        self.made.insert(new, made);
        self.nodes.go(from, to, Is::Made(made), Some(facts.id()));
        Ok(())
    }

    /// Has whoever has the node `ino` open have what is at `place` now.
    fn open_again(&mut self, ino: u64, place: &Place) {
        let since = self.common.hands.last_move();
        for open in self.opens.values_mut().filter(|open| open.ino == ino) {
            // One that cannot be opened keeps what the app wrote, which is
            // no longer anywhere: nothing of the person's is at stake.
            if let Ok(file) = open_file(&place.folder, &place.name, open.write) {
                open.file = file;
                open.path.clone_from(&place.path);
                open.since = since;
            }
        }
    }

    /// Changes the node `ino` as `change` says.
    ///
    /// # Errors
    ///
    /// EACCES where the app may change nothing, and what it fails with.
    pub fn change(&mut self, ino: u64, change: &Changes) -> io::Result<FileAttr> {
        let _changing = self.changing(ino)?;
        if self.nodes.is(ino) == Some(&Is::Gone) {
            return self.change_open(ino, change);
        }
        let place = match self.place(ino) {
            // It has another name since.
            Err(why)
                if why.raw_os_error() == Some(libc::ENOENT)
                    && self.opens.values().any(|open| open.ino == ino) =>
            {
                return self.change_open(ino, change);
            }
            place => place?.ok_or_else(never)?,
        };
        if !place.entry.change {
            return Err(denied());
        }
        let facts = self::facts(&place)?;
        let (uid, gid) = facts.owner;
        if change.uid.is_some_and(|to| to != uid) || change.gid.is_some_and(|to| to != gid) {
            return Err(never());
        }
        if let Some(size) = change.size {
            if facts.kind != Kind::File {
                return Err(error(libc::EISDIR));
            }
            open_file(&place.folder, &place.name, true)?.set_len(size)?;
        }
        if let Some(mode) = change.mode {
            // A link has none of its own, and what it leads to is not meant.
            if facts.kind == Kind::Link {
                return Err(error(libc::EOPNOTSUPP));
            }
            let mode = mode & 0o777 | if place.made { 0o600 } else { 0 };
            place.folder.set_mode_at(&place.name, mode)?;
        }
        if change.accessed.is_some() || change.modified.is_some() {
            let [accessed, modified] = [change.accessed, change.modified].map(|to| match to {
                None => Time::Keep,
                Some(TimeOrNow::Now) => Time::Now,
                Some(TimeOrNow::SpecificTime(at)) => {
                    // The kernel keeps no time before 1970.
                    let since = at.duration_since(UNIX_EPOCH).unwrap_or_default();
                    let seconds = i64::try_from(since.as_secs()).unwrap_or(i64::MAX);
                    Time::At { seconds, nanoseconds: since.subsec_nanos() }
                }
            });
            place.folder.set_times_at(&place.name, accessed, modified)?;
        }
        self.attr(ino)
    }

    /// Changes a file that has lost its name, for whoever has it open.
    fn change_open(&mut self, ino: u64, change: &Changes) -> io::Result<FileAttr> {
        if let Some(size) = change.size {
            let open = self.opens.iter().find(|(_, open)| open.ino == ino && open.write);
            let number = *open.ok_or_else(|| error(libc::ESTALE))?.0;
            self.is_open(number, true)?.file.set_len(size)?;
        }
        if change.mode.is_some() || change.accessed.is_some() || change.modified.is_some() {
            let open = self.opens.values().find(|open| open.ino == ino);
            let open = open.ok_or_else(|| error(libc::ESTALE))?;
            if !self.entry(open.number)?.change {
                return Err(denied());
            }
            if let Some(mode) = change.mode {
                open.file.set_permissions(Permissions::from_mode(mode & 0o777))?;
            }
            let at = |to| match to {
                TimeOrNow::Now => SystemTime::now(),
                TimeOrNow::SpecificTime(at) => at,
            };
            let mut times = FileTimes::new();
            if let Some(accessed) = change.accessed {
                times = times.set_accessed(at(accessed));
            }
            if let Some(modified) = change.modified {
                times = times.set_modified(at(modified));
            }
            open.file.set_times(times)?;
        }
        self.attr(ino)
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        save::end(&self.store);
        for copy in self.common.hands.ended(self.app.run) {
            save::remove_copy(&copy);
        }
    }
}

fn person() -> Who {
    Who { uid: sysapi::process::uid(), gid: sysapi::process::gid() }
}

fn time(at: Moment) -> SystemTime {
    UNIX_EPOCH + Duration::new(u64::try_from(at.0).unwrap_or(0), at.1)
}

fn kind(kind: Kind) -> FileType {
    match kind {
        Kind::File => FileType::RegularFile,
        Kind::Folder => FileType::Directory,
        Kind::Link => FileType::Symlink,
        // None is ever shown.
        Kind::Special => FileType::Socket,
    }
}

/// What `place` is, if an app may know of it.
fn facts(place: &Place) -> io::Result<Facts> {
    let facts = System.facts(&place.folder, &place.name)?;
    facts.filter(|facts| facts.kind != Kind::Special).ok_or_else(missing)
}

/// Which file is at `place` now. A drive with FAT numbers a file anew when it
/// gets another name.
fn id_at(place: &Place) -> OnDisk {
    facts(place).ok().map(|facts| facts.id())
}

/// Opens the file `name` in `folder`, if it is one.
pub(crate) fn open_file(folder: &Dir, name: &str, write: bool) -> io::Result<File> {
    let file = if write { folder.open_writable(name)? } else { folder.open_at(name, false)? };
    let file = File::from(file);
    // It may have been replaced since it was looked at: nothing is read from
    // a pipe or a device.
    match System.facts_of(Held::File(&file))?.kind {
        Kind::File => Ok(file),
        Kind::Folder => Err(error(libc::EISDIR)),
        Kind::Link | Kind::Special => Err(missing()),
    }
}

#[cfg(test)]
mod tests;
