// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Taking the names of a folder into the index: what is new in it, what
//! changed, and what is there no more.
//!
//! A file or folder that was moved is told by its number on the drive: it
//! is gone from one folder and new in another, and which of the two is
//! looked at first is chance. So what is missing in a folder is only noted
//! ([`Taking::missing`]) and taken out of the index at the end
//! ([`Taking::settle`]), when nothing that was moved is left to be found.
//!
//! A link to a folder shows as a folder, and has nothing in it: what is
//! behind it is found where it is ([`is_behind_link`]).

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use file_work::{is_in, join, split};
use finding::class::Class;
use finding::text::may_have_words;
use finding::walk::leads_to_folder;

use crate::rules::{Enters, Rules};
use crate::store::{Id, Inside, Result, Seen, Store, Thing};

/// What became of a thing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// It is this now.
    Put(Thing),
    /// It is no more.
    Gone(Id),
}

/// Takes names, and keeps what is left to do.
#[derive(Debug, Default)]
pub struct Taking {
    /// Folders that are to be looked at, since they are new, or in another
    /// place, where other rules may hold.
    pub folders: Vec<Id>,
    /// What changed since this was last emptied.
    pub changes: Vec<Change>,
    /// What was not found in its folder any more.
    missing: Vec<Id>,
    /// What moved within the folder that is looked at now, or into it.
    moved: BTreeSet<Id>,
    /// The folders that something was missing in, with the time that they
    /// are looked at for once it is gone.
    listed: Vec<(Id, i64)>,
}

/// What `about`, of the file or link `name` at `path`, says.
fn seen(path: &str, name: &str, about: &Metadata) -> Seen {
    let is_folder = about.is_dir() || about.is_symlink() && leads_to_folder(Path::new(path));
    Seen {
        class: if is_folder { Class::Folder } else { Class::of(name) },
        ino: about.ino(),
        size: if is_folder { 0 } else { about.len() },
        changed: changed(about),
        touched: if is_folder { 0 } else { nanoseconds(about.ctime(), about.ctime_nsec()) },
    }
}

/// When a file was changed, in nanoseconds from 1970.
#[must_use]
pub fn changed(about: &Metadata) -> i64 {
    nanoseconds(about.mtime(), about.mtime_nsec())
}

fn nanoseconds(seconds: i64, more: i64) -> i64 {
    seconds.saturating_mul(1_000_000_000).saturating_add(more)
}

/// Something that is in a folder now.
struct There {
    name: String,
    seen: Seen,
    /// Whether it is a file, and no link or pipe.
    is_file: bool,
    /// Whether it is a folder, and no link to one.
    is_folder: bool,
}

impl There {
    fn new(folder: &str, name: String) -> Option<There> {
        let path = join(folder, &name);
        let about = fs::symlink_metadata(&path).ok()?;
        let seen = seen(&path, &name, &about);
        Some(There { name, seen, is_file: about.is_file(), is_folder: about.is_dir() })
    }

    /// Whether it is what `old` was, which had another name or place.
    fn was(&self, old: &Thing) -> bool {
        let is_folder = self.seen.class == Class::Folder;
        let same = (self.seen.size, self.seen.changed) == (old.seen.size, old.seen.changed);
        self.seen.ino == old.seen.ino
            && is_folder == (old.seen.class == Class::Folder)
            && (is_folder || same)
    }
}

impl Taking {
    /// Whether something is missing that is still in the index.
    #[must_use]
    pub fn is_unsettled(&self) -> bool {
        !self.missing.is_empty()
    }

    /// Has the folders at the top be those of `rules`, and gives their
    /// numbers.
    ///
    /// # Errors
    ///
    /// What the store says, as for all that follow.
    pub fn tops(&mut self, store: &Store, rules: &Rules) -> Result<Vec<Id>> {
        let tops = rules.tops();
        let mut ids = Vec::new();
        for old in store.in_folder(0)? {
            if tops.contains(&old.name) {
                ids.push(old.id);
            } else {
                self.remove(store, old.id)?;
            }
        }
        for path in tops {
            if store.named(0, &path)?.is_none()
                && let Ok(about) = fs::symlink_metadata(&path)
                && about.is_dir()
            {
                let id = self.add(store, 0, &path, seen(&path, &path, &about), Inside::Nothing)?;
                self.folders.push(id);
                ids.push(id);
            }
        }
        Ok(ids)
    }

    /// Takes the names of the folder `id`, or only those of `names`.
    pub fn folder(
        &mut self,
        store: &Store,
        rules: &Rules,
        id: Id,
        names: Option<&BTreeSet<String>>,
    ) -> Result<()> {
        let Some(mut folder) = store.thing(id)? else { return Ok(()) };
        let Some(path) = store.path(&folder)? else { return Ok(()) };
        let enters = rules.enters(&path);
        if enters == Enters::Not || is_behind_link(rules, &path) {
            return self.empty(store, id);
        }
        // Its time before its names: what comes in between is seen the next
        // time, too.
        let time = fs::symlink_metadata(&path).map(|about| changed(&about));
        let there = match names {
            Some(names) => {
                Ok(names.iter().filter_map(|name| There::new(&path, name.clone())).collect())
            }
            None => all_in(&path),
        };
        let (Ok(time), Ok(there)) = (&time, &there) else {
            let error = time.err().or(there.err());
            // One that is not there is missing in the folder it was in. A
            // drive that only fails to read it says nothing of what is in
            // it.
            let is_closed = |error: io::Error| {
                matches!(error.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound)
            };
            return if error.is_some_and(is_closed) { self.empty(store, id) } else { Ok(()) };
        };
        let old = match names {
            Some(names) => {
                let old = names.iter().map(|name| store.named(id, name));
                old.filter_map(Result::transpose).collect::<Result<Vec<_>>>()?
            }
            None => store.in_folder(id)?,
        };
        let mut old: HashMap<String, Thing> =
            old.into_iter().map(|thing| (thing.name.clone(), thing)).collect();
        for there in there {
            let before = old.remove(&there.name).filter(|old| !self.moved.contains(&old.id));
            self.one(store, (id, enters), (there, names.is_some()), before)?;
        }
        if folder.seen.changed != *time {
            folder.seen.changed = *time;
            let was = folder.inside;
            self.change(store, folder, was)?;
        }
        old.retain(|_, thing| !self.moved.contains(&thing.id));
        self.moved.clear();
        let some_are_missing = !old.is_empty();
        self.missing.extend(old.values().map(|thing| thing.id));
        if names.is_none() {
            if some_are_missing {
                self.listed.push((id, *time));
            } else {
                store.listed(id, *time)?;
            }
        }
        Ok(())
    }

    /// Takes what is `there` in the folder `id`, which was `before`, if there
    /// was anything of that name. `is_told` says whether its name was told
    /// of, and not only seen in a look at them all.
    fn one(
        &mut self,
        store: &Store,
        (id, enters): (Id, Enters),
        (there, is_told): (&There, bool),
        before: Option<Thing>,
    ) -> Result<()> {
        let can_be_read = enters == Enters::All
            && there.is_file
            && may_have_words(there.seen.class, there.seen.size);
        let is_folder = there.seen.class == Class::Folder;
        let is_another = |old: &Thing| {
            let was_folder = old.seen.class == Class::Folder;
            was_folder != is_folder || is_folder && old.seen.ino != there.seen.ino
        };
        let mut before = before;
        if let Some(old) = before.take_if(|old| is_another(old)) {
            self.set_aside(store, old)?;
        }
        if let Some(mut now) = before {
            let was = now.clone();
            now.inside = match (can_be_read, now.inside) {
                (false, _) => Inside::Nothing,
                (true, Inside::Read | Inside::Unreadable) if now.seen == there.seen => now.inside,
                (true, _) => Inside::Waits,
            };
            now.seen = there.seen;
            // One that was made in the place of another can have its number,
            // too, and is told from it by its time, or by being told of.
            if there.is_folder && (is_told || now.listed != there.seen.changed) {
                self.folders.push(now.id);
            }
            return if now == was { Ok(()) } else { self.change(store, now, was.inside) };
        }
        if let Some(mut now) = Taking::moved(store, id, there)? {
            let was = now.inside;
            (now.folder, now.name) = (id, there.name.clone());
            now.inside = match (can_be_read, now.inside) {
                (false, _) => Inside::Nothing,
                (true, Inside::Nothing | Inside::Unreadable) => Inside::Waits,
                (true, inside) => inside,
            };
            now.seen = there.seen;
            let moved = now.id;
            self.moved.insert(moved);
            self.change(store, now, was)?;
            // Other rules may hold here for what is in it.
            if there.is_folder {
                self.all_below(store, moved)?;
            }
            return Ok(());
        }
        let inside = if can_be_read { Inside::Waits } else { Inside::Nothing };
        let new = self.add(store, id, &there.name, there.seen, inside)?;
        if there.is_folder {
            self.folders.push(new);
        }
        Ok(())
    }

    /// What `there` was before it was moved into the folder `id`; none when
    /// it is new, or one more name of a file that is still where it was.
    fn moved(store: &Store, id: Id, there: &There) -> Result<Option<Thing>> {
        for old in store.with_ino(there.seen.ino)? {
            if old.folder == 0 || !there.was(&old) {
                continue;
            }
            // No folder is in itself. Where the index has `id` in what `there`
            // was, others have the names of both now, which the look at the
            // folder they were in finds out. Until then `there` is new.
            if there.is_folder && store.is_in(id, old.id)? {
                continue;
            }
            let Some(path) = store.path(&old)? else { continue };
            let still = fs::symlink_metadata(&path).is_ok_and(|about| about.ino() == old.seen.ino);
            if !still {
                return Ok(Some(old));
            }
        }
        Ok(None)
    }

    /// Notes the folder `id` and all folders in it to be looked at.
    fn all_below(&mut self, store: &Store, id: Id) -> Result<()> {
        let mut look = vec![id];
        while let Some(folder) = look.pop() {
            self.folders.push(folder);
            look.extend(store.folders_in(folder)?);
        }
        Ok(())
    }

    fn add(
        &mut self,
        store: &Store,
        folder: Id,
        name: &str,
        seen: Seen,
        inside: Inside,
    ) -> Result<Id> {
        let id = store.add(folder, name, &seen, inside)?;
        let thing = Thing { id, folder, name: name.to_owned(), seen, listed: 0, inside };
        self.changes.push(Change::Put(thing));
        Ok(id)
    }

    /// Gives the name of the folder or file `old` to what has it now. What
    /// `old` is may have another name or place, where it is still to be
    /// found: until then it is one that is missing.
    fn set_aside(&mut self, store: &Store, mut old: Thing) -> Result<()> {
        // No name has this sign.
        old.name = format!("/{}", old.id);
        self.missing.push(old.id);
        store.change(&old, old.inside)
    }

    fn change(&mut self, store: &Store, now: Thing, was: Inside) -> Result<()> {
        // A file that waits to be read again is found by what it had until
        // then.
        if now.inside == Inside::Nothing && was != Inside::Nothing {
            store.forget_words(now.id)?;
        }
        store.change(&now, was)?;
        self.changes.push(Change::Put(now));
        Ok(())
    }

    fn remove(&mut self, store: &Store, id: Id) -> Result<()> {
        self.changes.extend(store.remove(id)?.into_iter().map(Change::Gone));
        Ok(())
    }

    /// Takes all out of the index that is in the folder `id`.
    pub fn empty(&mut self, store: &Store, id: Id) -> Result<()> {
        for thing in store.in_folder(id)? {
            self.remove(store, thing.id)?;
        }
        Ok(())
    }

    /// Takes out of the index what was missing in its folder, and was not
    /// found in another one meanwhile.
    pub fn settle(&mut self, store: &Store) -> Result<()> {
        for id in std::mem::take(&mut self.missing) {
            let Some(thing) = store.thing(id)? else { continue };
            let Some(path) = store.path(&thing)? else { continue };
            // It may be back by now, as a file is while another takes its
            // place.
            if fs::symlink_metadata(&path).is_err() {
                self.remove(store, id)?;
            }
        }
        for (id, time) in std::mem::take(&mut self.listed) {
            store.listed(id, time)?;
        }
        Ok(())
    }
}

/// Whether `path`, or a folder on the way to it from the top of `rules` that
/// it is in, is a link. What is only reached through a link is not opened,
/// watched or taken into the index.
pub fn is_behind_link(rules: &Rules, path: &str) -> bool {
    let tops = rules.tops();
    let Some(top) = tops.iter().find(|top| is_in(path, top)) else { return false };
    let mut at = path;
    loop {
        if fs::symlink_metadata(at).is_ok_and(|about| about.is_symlink()) {
            return true;
        }
        match split(at) {
            Some((above, _)) if at != top => at = above,
            _ => return false,
        }
    }
}

/// All that is in the folder at `path`, but what has a name that is no
/// text.
fn all_in(path: &str) -> io::Result<Vec<There>> {
    let entries = fs::read_dir(Path::new(path))?;
    let name = |entry: io::Result<fs::DirEntry>| entry.ok()?.file_name().into_string().ok();
    Ok(entries.filter_map(name).filter_map(|name| There::new(path, name)).collect())
}

#[cfg(test)]
mod tests;
