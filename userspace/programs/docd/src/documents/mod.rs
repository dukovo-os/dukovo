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
//!   very folder, and never docd's own ([`Tree::is_hidden`]).
//! - It sees no pipe, socket or device, sets no set-ID bit, and gives no file
//!   to anybody else.
//!
//! An app that was handed one file and not its folder still saves as programs
//! do: it makes another file beside it and renames that one over it. The
//! other file is in docd's own folder until then ([`save`]).

mod nodes;
mod save;

pub use self::save::{remove_copy, tidy};

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io;
use std::path::PathBuf;

use file_job::files::{Facts, Files, Held, Kind, reach};
use file_job::system::System;
use file_job::why::error;
use file_types::marks::{URL, ZONE};
use file_work::plan::Moment;
use file_work::{is_in, join, split};
use sysapi::dir::{Dir, c_name};
use sysapi::fs::Time;

use self::nodes::{Is, Nodes};
use crate::hands::{Entry, Hands, number};
use crate::recent::Recents;
use crate::who::App;

/// The most bytes one read gives.
const READ_MAX: usize = 1 << 20;

/// How many files an app has open here at the most, and how many it makes
/// beside those it was handed.
const OPEN_MAX: usize = 1_000;

/// The start of the names of attributes that programs may use.
const NOTES: &str = "user.";

/// What the folder of a copy that docd made for an app is called, before its
/// number.
pub const COPY: &str = "copy-";

/// What a file here is said to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attr {
    /// Its node.
    pub ino: u64,
    /// What it is: a file, a folder or a link.
    pub kind: Kind,
    /// Its size.
    pub size: u64,
    /// How many bytes the drive holds for it.
    pub held: u64,
    /// Who may do what with it: nobody may change what the app may not.
    pub mode: u16,
    /// How many names it has.
    pub links: u64,
    /// When it was read last.
    pub accessed: Moment,
    /// When it was changed last.
    pub modified: Moment,
    /// When anything of it was changed last, its rights too.
    pub changed: Moment,
}

/// What is to be another way of a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// Its permissions.
    pub mode: Option<u32>,
    /// Its size.
    pub size: Option<u64>,
    /// When it was read last.
    pub accessed: Option<Time>,
    /// When it was changed last.
    pub modified: Option<Time>,
}

/// A name in a folder here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// Where a listing goes on after it.
    pub number: u64,
    /// What it is.
    pub kind: Kind,
    /// The name.
    pub name: String,
}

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
}

/// What is the same for all runs.
#[derive(Clone, Debug)]
pub struct Common {
    /// What the apps have.
    pub hands: Hands,
    /// The files used lately.
    pub recents: Recents,
    /// The person's home.
    pub home: String,
    /// Docd's own folder in it, which no app is ever shown.
    pub state: String,
    /// The time on the wall.
    pub now: fn() -> Moment,
}

/// The `/documents` of one run of an app.
pub struct Tree {
    common: Common,
    app: App,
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
        Ok(Tree {
            common,
            app,
            store,
            made: BTreeMap::new(),
            made_last: 0,
            nodes: Nodes::new(after),
            opens: HashMap::new(),
            opened_last: 0,
        })
    }

    // Where things are.

    /// Whether what is at `path` in the folder at `chosen`, which the person
    /// gave an app, is kept from the app.
    fn is_hidden(&self, chosen: &Entry, path: &str) -> bool {
        let Common { home, state, .. } = &self.common;
        if chosen.copy && is_in(path, &chosen.place) {
            return false;
        }
        if is_in(path, state) {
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
        if first != entry.name() {
            let made = self.made.get(&(number, first.to_owned())).ok_or_else(missing)?;
            if !names.is_empty() {
                return Err(error(libc::ENOTDIR));
            }
            let folder = Dir::open(self.store.to_str().ok_or_else(missing)?)?;
            let (name, path) = (made.to_string(), String::new());
            return Ok(Place { number, entry, folder, name, path, made: true });
        }
        let path = names.iter().rev().fold(entry.place.clone(), |path, name| join(&path, name));
        if self.is_hidden(&entry, &path) {
            return Err(missing());
        }
        let (folder, name) = split(&path).ok_or_else(|| error(libc::EINVAL))?;
        let (folder, name) = (reach(&System, folder)?, name.to_owned());
        Ok(Place { number, entry, folder, name, path, made: false })
    }

    /// As [`Tree::place_in`], for one who changes what is there.
    fn place_to_change(&self, parent: u64, name: &str) -> io::Result<Place> {
        let place = self.place_in(parent, name)?;
        if place.entry.change { Ok(place) } else { Err(denied()) }
    }

    /// What `place` is, with what an app may know of it.
    fn facts(&self, place: &Place) -> io::Result<Facts> {
        System
            .facts(&place.folder, &place.name)?
            .filter(|facts| facts.kind != Kind::Special)
            .ok_or_else(missing)
    }

    fn attr_of(ino: u64, facts: &Facts, change: bool) -> Attr {
        let may = if change { 0o777 } else { 0o555 };
        Attr {
            ino,
            kind: facts.kind,
            size: facts.seen.size,
            held: facts.held,
            mode: (facts.mode & may) as u16,
            links: facts.links,
            accessed: facts.accessed,
            modified: facts.seen.modified,
            changed: facts.seen.changed,
        }
    }

    /// A folder that is only here.
    fn folder_attr(ino: u64, change: bool, at: Moment) -> Attr {
        Attr {
            ino,
            kind: Kind::Folder,
            size: 0,
            held: 0,
            mode: if change { 0o700 } else { 0o500 },
            links: 2,
            accessed: at,
            modified: at,
            changed: at,
        }
    }

    // Looking.

    /// What `name` in the folder `parent` is. The kernel has its node once
    /// more from then on.
    ///
    /// # Errors
    ///
    /// ENOENT when it is not there for this app.
    pub fn look(&mut self, parent: u64, name: &str) -> io::Result<Attr> {
        if self.nodes.is(parent) == Some(&Is::Root) {
            let number = number(name).ok_or_else(missing)?;
            let entry = self.common.hands.sees(self.app.run, number).ok_or_else(missing)?;
            let ino = self.nodes.find(parent, name, Is::Number(number), Kind::Folder);
            return Ok(Self::folder_attr(ino, entry.change && !entry.folder, entry.used));
        }
        let place = self.place_in(parent, name)?;
        let facts = self.facts(&place)?;
        let is = if place.made { Is::Made(number(&place.name).unwrap_or(0)) } else { Is::Real };
        let ino = self.nodes.find(parent, name, is, facts.kind);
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
    pub fn attr(&self, ino: u64) -> io::Result<Attr> {
        match self.nodes.is(ino) {
            Some(Is::Root) => Ok(Self::folder_attr(ino, false, Moment::default())),
            Some(Is::Number(number)) => {
                let entry = self.entry(*number)?;
                Ok(Self::folder_attr(ino, entry.change && !entry.folder, entry.used))
            }
            // One that lost its name, for whoever has it open.
            Some(Is::Gone) => {
                let open = self.opens.values().find(|open| open.ino == ino);
                let open = open.ok_or_else(|| error(libc::ESTALE))?;
                let change = self.entry(open.number)?.change;
                Ok(Self::attr_of(ino, &System.facts_of(Held::File(&open.file))?, change))
            }
            _ => {
                let place = self.place(ino)?.ok_or_else(missing)?;
                Ok(Self::attr_of(ino, &self.facts(&place)?, place.entry.change))
            }
        }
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

    /// What is in the folder `ino`, from what comes after the number `after`.
    ///
    /// # Errors
    ///
    /// What reading it fails with.
    pub fn list(&mut self, ino: u64, after: u64) -> io::Result<Vec<Listed>> {
        let rows: Vec<(String, Kind)> = match self.nodes.is(ino) {
            Some(Is::Root) => {
                let seen = self.common.hands.seen(self.app.run);
                seen.into_iter().map(|number| (number.to_string(), Kind::Folder)).collect()
            }
            Some(&Is::Number(number)) => {
                let entry = self.entry(number)?;
                let handed = self.place_in(ino, entry.name()).and_then(|place| self.facts(&place));
                let handed = handed.ok().map(|facts| (entry.name().to_owned(), facts.kind));
                let made = self.made.range((number, String::new())..(number + 1, String::new()));
                let made = made.map(|((_, name), _)| (name.clone(), Kind::File));
                handed.into_iter().chain(made).collect()
            }
            _ => {
                let place = self.place(ino)?.ok_or_else(missing)?;
                let folder = System.enter(&place.folder, &place.name)?;
                let kinds = System.kinds(&folder)?.into_iter();
                let kinds = kinds.filter_map(|(name, kind)| {
                    let kind = match kind {
                        Some(kind) => kind,
                        None => System.facts(&folder, &name).ok()??.kind,
                    };
                    let path = join(&place.path, &name);
                    (kind != Kind::Special && !self.is_hidden(&place.entry, &path))
                        .then_some((name, kind))
                });
                kinds.collect()
            }
        };
        let listed = self.nodes.list(ino, rows, after).into_iter();
        Ok(listed.map(|(number, name, kind)| Listed { number, kind, name }).collect())
    }

    /// The room on the drive that the node `ino` is on.
    ///
    /// # Errors
    ///
    /// None in practice for a drive that is there.
    pub fn room(&self, ino: u64) -> io::Result<libc::statvfs> {
        match self.place(ino) {
            Ok(Some(place)) => place.folder.statvfs(),
            _ => Dir::open(&self.common.home)?.statvfs(),
        }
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
        let file = open_file(&place.folder, &place.name, write)?;
        self.opened(Open { ino, number: place.number, write, file })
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
    /// change it if it is to `write`.
    fn is_open(&self, number: u64, write: bool) -> io::Result<&Open> {
        let open = self.opens.get(&number).ok_or_else(|| error(libc::EBADF))?;
        let entry = self.entry(open.number)?;
        if write && !open.write {
            return Err(error(libc::EBADF));
        }
        if write && !entry.change { Err(denied()) } else { Ok(open) }
    }

    /// Reads up to `size` bytes of the open file at `at`.
    ///
    /// # Errors
    ///
    /// EACCES once the file was taken back, and what reading fails with.
    pub fn read(&self, number: u64, at: u64, size: usize) -> io::Result<Vec<u8>> {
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
    /// As [`Tree::read`]'s.
    pub fn write(&self, number: u64, at: u64, bytes: &[u8]) -> io::Result<()> {
        System.write(&self.is_open(number, true)?.file, at, bytes)
    }

    /// Has what was written to the open file on the disk.
    ///
    /// # Errors
    ///
    /// As [`Tree::read`]'s.
    pub fn sync(&self, number: u64) -> io::Result<()> {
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
    pub fn create(&mut self, parent: u64, name: &str, mode: u32) -> io::Result<(Attr, u64)> {
        let mode = mode & 0o777;
        let beside = match self.nodes.is(parent) {
            Some(&Is::Number(number)) => Some((number, self.entry(number)?)),
            _ => None,
        };
        if let Some((number, entry)) = &beside
            && entry.name() != name
        {
            if !entry.change || entry.folder {
                return Err(denied());
            }
            return self.make_beside(parent, *number, name, mode);
        }
        let place = self.place_to_change(parent, name)?;
        let file = System.create(&place.folder, &place.name, mode)?;
        save::is_new(&self.app, &file);
        if beside.is_some() {
            // Not each file that is made in a folder.
            self.common.recents.used(&[place.path], Some(&self.app.key.id), (self.common.now)());
        }
        self.has_made(parent, name, Open { ino: 0, number: place.number, write: true, file })
    }

    /// Makes a file beside the one with `number`, in docd's own folder.
    fn make_beside(
        &mut self,
        parent: u64,
        number: u64,
        name: &str,
        mode: u32,
    ) -> io::Result<(Attr, u64)> {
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
        self.has_made(parent, name, Open { ino: 0, number, write: true, file })
    }

    /// Takes that `name` in `parent` was made and is open.
    fn has_made(&mut self, parent: u64, name: &str, open: Open) -> io::Result<(Attr, u64)> {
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
    pub fn make_folder(&mut self, parent: u64, name: &str, mode: u32) -> io::Result<Attr> {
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
        let place = self.place_to_change(parent, name)?;
        if folder {
            if matches!(self.nodes.is(parent), Some(Is::Number(_))) {
                return Err(never());
            }
            System.remove_folder(&place.folder, &place.name)?;
        } else {
            self.facts(&place)?;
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
        let source = self.place_to_change(from.0, from.1)?;
        let facts = self.facts(&source)?;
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
            let target = self.place_to_change(to.0, to.1)?;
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
            self.nodes.go(from, to, Is::Real);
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
            if let Some(ino) = self.nodes.go(from, to, Is::Real) {
                self.open_again(ino, &target);
            }
            return Ok(());
        }
        c_name(to.1)?;
        let new = (source.number, to.1.to_owned());
        if let Some(old) = self.made.get(&new).copied() {
            if !replace {
                return Err(error(libc::EEXIST));
            }
            System.remove(&source.folder, &old.to_string())?;
        }
        self.made.remove(&(source.number, from.1.to_owned()));
        self.made.insert(new, made);
        self.nodes.go(from, to, Is::Made(made));
        Ok(())
    }

    /// Has whoever has the node `ino` open have what is at `place` now.
    fn open_again(&mut self, ino: u64, place: &Place) {
        for open in self.opens.values_mut().filter(|open| open.ino == ino) {
            // One that cannot be opened keeps what the app wrote, which is
            // no longer anywhere: nothing of the person's is at stake.
            if let Ok(file) = open_file(&place.folder, &place.name, open.write) {
                open.file = file;
            }
        }
    }

    /// Changes the node `ino` as `change` says.
    ///
    /// # Errors
    ///
    /// EACCES where the app may change nothing, and what it fails with.
    pub fn change(&mut self, ino: u64, change: Change) -> io::Result<Attr> {
        if self.nodes.is(ino) == Some(&Is::Gone) {
            return self.change_open(ino, change);
        }
        let place = self.place(ino)?.ok_or_else(never)?;
        if !place.entry.change {
            return Err(denied());
        }
        let facts = self.facts(&place)?;
        if let Some(size) = change.size {
            if facts.kind != Kind::File {
                return Err(error(libc::EISDIR));
            }
            open_file(&place.folder, &place.name, true)?.set_len(size)?;
        }
        if let Some(mode) = change.mode {
            // A link has none, and the kernel changes the one it leads to.
            if facts.kind == Kind::Link {
                return Err(error(libc::EOPNOTSUPP));
            }
            let mode = mode & 0o777 | if place.made { 0o600 } else { 0 };
            place.folder.set_mode_at(&place.name, mode)?;
        }
        if change.accessed.is_some() || change.modified.is_some() {
            let [accessed, modified] =
                [change.accessed, change.modified].map(|time| time.unwrap_or(Time::Keep));
            place.folder.set_times_at(&place.name, accessed, modified)?;
        }
        self.attr(ino)
    }

    /// Changes a file that has lost its name, for whoever has it open.
    fn change_open(&self, ino: u64, change: Change) -> io::Result<Attr> {
        if let Some(size) = change.size {
            let open = self.opens.iter().find(|(_, open)| open.ino == ino && open.write);
            let (number, _) = open.ok_or_else(|| error(libc::ESTALE))?;
            self.is_open(*number, true)?.file.set_len(size)?;
        }
        self.attr(ino)
    }

    // Notes.

    /// The attribute `name` of the node `ino`.
    ///
    /// # Errors
    ///
    /// ENODATA when it has none of the name.
    pub fn note(&self, ino: u64, name: &str) -> io::Result<Vec<u8>> {
        let place = self.place(ino)?.ok_or_else(|| error(libc::ENODATA))?;
        self.facts(&place)?;
        if !name.starts_with(NOTES) {
            return Err(error(libc::ENODATA));
        }
        place.folder.xattr_at(&place.name, name)
    }

    /// The names of the attributes of the node `ino`.
    ///
    /// # Errors
    ///
    /// What reading them fails with.
    pub fn notes(&self, ino: u64) -> io::Result<Vec<String>> {
        let Some(place) = self.place(ino)? else { return Ok(Vec::new()) };
        let held = match self.facts(&place)?.kind {
            Kind::File => place.folder.open_at(&place.name, false)?,
            Kind::Folder => place.folder.open_at(&place.name, true)?,
            Kind::Link | Kind::Special => return Ok(Vec::new()),
        };
        let names = sysapi::fs::xattr_names_of(held)?.into_iter();
        let names = names.filter_map(|name| name.into_string().ok());
        Ok(names.filter(|name| name.starts_with(NOTES)).collect())
    }

    /// Gives the node `ino` the attribute `name` with `value`, or takes it
    /// away.
    ///
    /// # Errors
    ///
    /// EPERM for one that programs do not set or that says where the file
    /// came from, EACCES where the app may change nothing.
    pub fn set_note(&self, ino: u64, name: &str, value: Option<&[u8]>) -> io::Result<()> {
        let place = self.place(ino)?.ok_or_else(never)?;
        if !place.entry.change {
            return Err(denied());
        }
        self.facts(&place)?;
        if !name.starts_with(NOTES) || is_origin(name) {
            return Err(never());
        }
        place.folder.set_xattr_at(&place.name, name, value)
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.store);
        for copy in self.common.hands.ended(self.app.run) {
            save::remove_copy(&copy);
        }
    }
}

/// Whether the attribute `name` says where a file came from (ADR 1228): an
/// app sees it and does not change it.
fn is_origin(name: &str) -> bool {
    [URL, ZONE].iter().any(|origin| origin.eq_ignore_ascii_case(name))
}

/// Opens the file `name` in `folder`, if it is one.
fn open_file(folder: &Dir, name: &str, write: bool) -> io::Result<File> {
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
