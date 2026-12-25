// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Unpacking an archive (ADR 1229). A worker that can reach no other file
//! reads it and says what is in it; the files are made here, so here is
//! where it is made sure that nothing in an archive reaches a place outside
//! the folder it is unpacked into:
//!
//! - a name is taken apart, and one with a `..` or a `/` at its start is
//!   left out;
//! - each folder on the way is entered from the one it is in, which is held
//!   open, and never through a link;
//! - a link leads only up to that folder and to plain names below it;
//! - an archive that swells to more than a thousand times its size, or has
//!   more than a million things, goes on only when somebody says so.
//!
//! All of it goes into a folder with the name of what is half done, which
//! gets its own name at the end: until then nothing shows as unpacked.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::Arc;

use file_inside::unpack::{Failed, PIECE_MAX, Piece, Thing, Unpacking, What};
use file_work::archive::{Password, Trouble, Unpack};
use file_work::names;
use file_work::plan::{Item, Moment, Step, Word};
use file_work::said::{Limits, NotKept, Report, Why};

use super::copy::{Taken, To};
use super::handed::most;
use super::make::nothing;
use super::{At, DEPTH_MAX, Done, Halt, Job, Place};
use crate::files::{Dress, Facts, Files, Held, Kind, ListsFrom};
use crate::talk::Talk;
use crate::why::{because, is_unsupported};

/// How many times its size an archive unpacks to before somebody is asked,
/// and how much it may in any case: a small file of zeros packs very well.
const SWELLS: u64 = 1_000;
const SWELLS_LEAST: u64 = if cfg!(test) { 1 << 12 } else { 64 << 20 };
/// How many things one has before somebody is asked.
const THINGS_MOST: u64 = if cfg!(test) { 100 } else { 1_000_000 };
/// How many bytes a drive that can be taken out holds in memory before they
/// are written out and count.
const HOLDS: u64 = if cfg!(test) { 64 } else { 64 << 20 };
/// A hole is made where this much of a file is empty.
const GRAIN: usize = if cfg!(test) { 4 } else { 64 << 10 };
/// How many numbers a name is tried with that another thing has already.
const TRIES: usize = 100;
/// How many folders have their rights and times set at the end.
const DRESSED_MOST: usize = 1_000_000;

/// What came of an archive.
enum Came {
    /// All that could come out of it.
    Out,
    /// It needs a password; `wrong` is whether it had one.
    Locked { wrong: bool },
}

/// What is made of an archive, as long as it is half done.
struct Goal<F: Files> {
    /// The folder all of it goes into.
    top: At<F>,
    /// The path that the folder is to have.
    path: String,
    /// Whether it goes to a shared folder, whose access list then says who
    /// may use what comes out, and not the archive.
    is_shared: bool,
    /// The folders from there to where the last thing went, each with its
    /// name in the archive.
    chain: Vec<(String, At<F>)>,
    /// The paths in the archive that files and links were made for, as
    /// numbers.
    made: HashSet<u64>,
    /// Those of them that have another name here, since one that is the
    /// same to the drive was there first.
    renamed: HashMap<String, String>,
    /// The folders the archive had something to say of.
    folders: Vec<(String, Option<u32>, Option<i64>)>,
    /// Whether a link leads to something beside itself or a folder it is in
    /// at the top: then all has to stay in one folder.
    leads_up: bool,
    /// How many things and bytes came out, and at how many somebody is
    /// asked.
    things: (u64, u64),
    bytes: (u64, u64),
    /// The bytes that are not written out yet, on a drive that can go.
    unsaved: u64,
}

impl<F: Files> Goal<F> {
    /// The permissions of what the archive gives `mode`.
    fn mode(&self, mode: Option<u32>) -> Option<u32> {
        if self.is_shared { mode.map(most) } else { mode }
    }
}

/// A file that is being written.
struct Open<F: Files> {
    at: At<F>,
    name: String,
    /// Its path in the archive.
    path: String,
    file: F::File,
    /// How long it is, and up to where it was written.
    size: u64,
    written: u64,
    changed: Option<i64>,
}

/// The parts of a name in an archive, none for the top itself; none at all
/// for one that leads out.
fn way(path: &str) -> Option<Vec<&str>> {
    let parts: Vec<&str> = path.split('/').filter(|part| !matches!(*part, "" | ".")).collect();
    (!path.starts_with('/') && !parts.contains(&"..")).then_some(parts)
}

/// How far a link that is `depth` folders below the top leads up, if it
/// leads nowhere but into the top: first up, and then along plain names.
fn leads(target: &str, depth: usize) -> Option<usize> {
    if target.is_empty() || target.starts_with('/') {
        return None;
    }
    let parts = || target.split('/').filter(|part| !matches!(*part, "" | "."));
    let up = parts().take_while(|part| *part == "..").count();
    (up <= depth && !parts().skip(up).any(|part| part == "..")).then_some(up)
}

fn trouble(why: Failed) -> Why {
    match why {
        Failed::Damaged => Why::Archive(Trouble::Damaged),
        Failed::Locked | Failed::WrongPassword => Why::Archive(Trouble::Locked),
        Failed::Method => Why::Archive(Trouble::Method),
        Failed::Unread => Why::Unreadable,
    }
}

/// Has `make` make something called `name` in `folder`. What has the name
/// goes if `replaces`; else the next free one is taken, as for `a` after `A`
/// on a drive to which they are one name. A folder never goes.
fn make_new<F: Files, V>(
    files: &F,
    folder: &F::Folder,
    name: &str,
    replaces: bool,
    make: impl Fn(&str) -> io::Result<V>,
) -> io::Result<(V, String)> {
    let mut name = name.to_owned();
    for _ in 0..TRIES {
        match make(&name) {
            Err(e) if e.raw_os_error() == Some(libc::EEXIST) => {}
            made => return Ok((made?, name)),
        }
        match files.facts(folder, &name)? {
            Some(there) if there.kind == Kind::Folder => break,
            Some(_) if replaces => files.remove(folder, &name)?,
            Some(_) => name = names::next(&name, false),
            None => {}
        }
    }
    Err(because(Why::Taken))
}

impl<F: Files, T: Talk> Job<'_, F, T> {
    /// Takes the archives' sizes as what there is to do: how much is in
    /// them shows on the way.
    pub(super) fn look_at_archives(&mut self, items: &[Item]) {
        for item in items {
            self.pace.bytes_of += self.facts_at(&item.path).map_or(0, |facts| facts.seen.size);
        }
    }

    pub(super) fn unpack_item(&mut self, item: &Item, how: &Unpack) -> Done<()> {
        let Some((from, name, facts)) = self.source(item)? else { return Ok(()) };
        let Some((into, mut to)) = self.target(item)? else { return Ok(()) };
        if facts.kind != Kind::File {
            self.leave(&item.path, item.to.as_deref(), Why::Archive(Trouble::Method));
            return Ok(());
        }
        if self.again {
            // It could not be taken away from a drive that went.
            self.clear_in(&into)?;
        }
        // An earlier run said that it has this very name, or an earlier round
        // gave it one, before a drive went.
        let is_there = if self.plan.going_on && !item.free {
            self.files.facts(&into.folder, &to.name).is_ok_and(|there| there.is_some())
        } else {
            self.again
                && self.files.names(&into.folder).is_ok_and(|names| {
                    names.iter().any(|name| self.is_own(&into.path_of(name), &item.path))
                })
        };
        if is_there {
            self.count();
            return Ok(());
        }
        if self.tried(&item.path, item.to.as_deref(), |files| into.look(files))?.is_none() {
            return Ok(());
        }
        let before = (self.pace.done, self.pace.bytes, self.open.left.len());
        let mut how = how.clone();
        to.free = true;
        loop {
            let part = names::part(&to.name, self.plan.mark, self.files.random());
            self.will_change(&into);
            let made = self.tried(&item.path, item.to.as_deref(), |files| {
                files.make_folder(&into.folder, &part, 0o777)
            })?;
            if made.is_none() {
                return Ok(());
            }
            let came = self.unpack((&from, &name, &facts), (&into, &part, &mut to), &how);
            // What is whole has another name by now.
            self.drop_copy(&into, &part);
            let Came::Locked { wrong } = came? else {
                // Many formats do not say before how much there is.
                let left = self.open.left.len() as u64 + self.open.left_more;
                self.pace.of = self.pace.done + left;
                return Ok(());
            };
            (self.pace.done, self.pace.bytes) = (before.0, before.1);
            self.open.left.truncate(before.2);
            how.password = Some(self.ask_password(&item.path, wrong)?);
        }
    }

    /// Waits for the password of the archive at `path`.
    pub(super) fn ask_password(&mut self, path: &str, wrong: bool) -> Done<Password> {
        self.talk.say(Report::Locked { path: path.to_owned(), wrong });
        loop {
            match self.talk.hear(None) {
                Some(Word::Password(password)) => {
                    self.pace.rested();
                    self.talk.say(Report::Going);
                    return Ok(password);
                }
                Some(Word::Stop) => return Err(Halt::Stopped),
                Some(Word::Check(check)) => self.check = check,
                _ => {}
            }
        }
    }

    /// Has a worker unpack the archive `name` into the folder `part`, and
    /// gives what is in it the name `to` in `into`.
    fn unpack(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        (into, part, to): (&At<F>, &str, &mut To),
        how: &Unpack,
    ) -> Done<Came> {
        let (archive, path) = (from.path_of(name), into.path_of(&to.name));
        let Some((top, _)) = self.enter(into, part, None)? else { return Ok(Came::Out) };
        let worker = self.tried(&archive, Some(&path), |files| {
            files.unpack(&files.open(&from.folder, name)?, name, how.clone())
        })?;
        let Some(mut worker) = worker else { return Ok(Came::Out) };
        let left = self.open.left.len();
        let size = facts.seen.size;
        let mut goal = Goal {
            top: Arc::new(top),
            path,
            is_shared: into.handed().is_some(),
            chain: Vec::new(),
            made: HashSet::new(),
            renamed: HashMap::new(),
            folders: Vec::new(),
            leads_up: false,
            things: (0, THINGS_MOST),
            bytes: (0, size.saturating_mul(SWELLS).max(SWELLS_LEAST)),
            unsaved: 0,
        };
        let over = self.take_out(&archive, size, &mut worker, &mut goal)?;
        let wrong = over == Some(Failed::WrongPassword);
        if wrong || over == Some(Failed::Locked) && how.password.is_none() {
            return Ok(Came::Locked { wrong });
        }
        if let Some(over) = over {
            // Locked in a way that is not read, if a password was given.
            let over = if over == Failed::Locked { Failed::Method } else { over };
            self.leave(&archive, Some(&goal.path), trouble(over));
        }
        self.dress_folders(&goal)?;
        self.finish((from, name, facts), (into, part, to), &goal, left)?;
        Ok(Came::Out)
    }

    /// Makes what comes out of `worker`, and gives how it ended.
    fn take_out(
        &mut self,
        archive: &str,
        size: u64,
        worker: &mut Unpacking,
        goal: &mut Goal<F>,
    ) -> Done<Option<Failed>> {
        let before = self.pace.bytes;
        let done = self.pace.done;
        let is_fleeting = self.drive(&goal.top).is_fleeting();
        let mut open: Option<Open<F>> = None;
        loop {
            self.listen()?;
            let taken = worker.taken().min(size);
            if is_fleeting && goal.unsaved >= HOLDS {
                self.tried(&goal.path, None, |files| files.write_out(&goal.top.folder))?;
            }
            if !is_fleeting || goal.unsaved >= HOLDS {
                goal.unsaved = 0;
                self.pace.bytes = before + taken;
            }
            let Ok(piece) = worker.hear() else {
                // It is gone, or no longer its own master.
                if let Some(open) = open {
                    let _ = self.files.remove(&open.at.folder, &open.name);
                }
                return Ok(Some(Failed::Damaged));
            };
            match piece {
                Piece::Waits => {}
                Piece::Holds(holds) => {
                    self.pace.of = done + holds.things;
                    let room = self.files.room(&goal.top.folder);
                    if let Some(room) = room.filter(|room| holds.bytes > *room && !holds.locked) {
                        let room = Some((holds.bytes, room));
                        self.talk.say(Report::Before(Limits { room, ..Limits::default() }));
                        self.wait_for_go()?;
                    }
                }
                Piece::Thing(thing) => {
                    goal.things.0 += 1;
                    self.is_no_bomb(goal, archive)?;
                    open = self.make_thing(goal, &thing)?;
                }
                Piece::Bytes(bytes) => {
                    if let Some(to) = &mut open
                        && !self.write_more(goal, to, bytes)?
                    {
                        open = None;
                    }
                    self.is_no_bomb(goal, archive)?;
                }
                Piece::End(how) => {
                    if let Some(open) = open.take() {
                        self.end_file(goal, open, how)?;
                    }
                }
                Piece::Over(over) => {
                    if over.is_none() {
                        self.pace.bytes = before + size;
                    }
                    return Ok(over);
                }
            }
        }
    }

    /// Asks whether it goes on once the archive has more in it than an
    /// honest one is likely to have.
    fn is_no_bomb(&mut self, goal: &mut Goal<F>, archive: &str) -> Done<()> {
        for (now, most) in [&mut goal.things, &mut goal.bytes] {
            if now > most {
                self.hold(&Why::Archive(Trouble::Swells), archive)?;
                self.went_on();
                *most = u64::MAX;
            }
        }
        Ok(())
    }

    /// Makes `thing`. A file is given back open: its bytes follow.
    fn make_thing(&mut self, goal: &mut Goal<F>, thing: &Thing) -> Done<Option<Open<F>>> {
        let shown = file_work::join(&goal.path, thing.path.trim_matches('/'));
        self.pace.at(&shown);
        let outside = Why::Archive(Trouble::Outside);
        let Some(parts) = way(&thing.path) else {
            self.leave(&shown, None, outside);
            return Ok(None);
        };
        if parts.len() > DEPTH_MAX {
            self.leave(&shown, None, Why::TooDeep);
            return Ok(None);
        }
        let path = parts.join("/");
        let folders = match thing.what {
            What::Folder => &parts[..],
            _ => parts.split_last().map_or(&[][..], |(_, folders)| folders),
        };
        let Some(at) = self.way_to(goal, folders, &shown)? else { return Ok(None) };
        let Some(name) = parts.last() else {
            self.count();
            return Ok(None);
        };
        let new = goal.renamed.get(&path).cloned().unwrap_or_else(|| self.name_for(goal, name));
        let replaces = goal.made.contains(&self.hash(&path));
        let made = match &thing.what {
            What::Folder => {
                if goal.folders.len() < DRESSED_MOST && (thing.mode, thing.changed) != (None, None)
                {
                    goal.folders.push((path, thing.mode, thing.changed));
                }
                self.count();
                return Ok(None);
            }
            What::File => {
                // The person's umask holds for it. Bits that have it run as
                // somebody else are never taken from an archive.
                let mode = goal.mode(thing.mode).map_or(0o666, |mode| mode & 0o777 | 0o600);
                let made = self.tried(&shown, None, |files| {
                    make_new(files, &at.folder, &new, replaces, |name| {
                        files.create(&at.folder, name, mode)
                    })
                })?;
                let Some((file, name)) = made else { return Ok(None) };
                self.came_out(goal, &path, &new, &name);
                let changed = thing.changed;
                return Ok(Some(Open { at, name, path, file, size: 0, written: 0, changed }));
            }
            What::Link(target) => {
                let Some(up) = leads(target, folders.len()) else {
                    self.leave(&shown, None, outside);
                    return Ok(None);
                };
                goal.leads_up |= up == folders.len();
                self.tried(&shown, None, |files| {
                    make_new(files, &at.folder, &new, replaces, |name| {
                        let made = files.make_link(&at.folder, name, target);
                        made.map_err(|e| if is_unsupported(&e) { because(Why::NoLinks) } else { e })
                    })
                })?
            }
            What::Same(first) => {
                let Some(first) = way(first).filter(|first| !first.is_empty()) else {
                    self.leave(&shown, None, outside);
                    return Ok(None);
                };
                return self.make_same(goal, &first, (&at, &path, &new, &shown)).map(|()| None);
            }
            What::Special => {
                self.leave(&shown, None, Why::Special);
                return Ok(None);
            }
        };
        if let Some(((), name)) = made {
            self.came_out(goal, &path, &new, &name);
            self.count();
        }
        Ok(None)
    }

    /// Gives the file or link that `first` leads to the name `new` in `at`
    /// too, or copies it where the drive has no second names.
    fn make_same(
        &mut self,
        goal: &mut Goal<F>,
        first: &[&str],
        (at, path, new, shown): (&At<F>, &str, &str, &str),
    ) -> Done<()> {
        let key = first.join("/");
        // It is itself: there is nothing to do, and it must not go.
        if key == path {
            self.count();
            return Ok(());
        }
        let Some((name, folders)) = first.split_last() else { return Ok(()) };
        if !goal.made.contains(&self.hash(&key)) {
            self.leave(shown, None, Why::Missing);
            return Ok(());
        }
        let name = goal.renamed.get(&key).cloned().unwrap_or_else(|| self.name_for(goal, name));
        let Some(from) = self.way_to(goal, folders, shown)? else { return Ok(()) };
        let replaces = goal.made.contains(&self.hash(path));
        // Either it has the name now, or the file to copy and its copy.
        let made = self.tried(shown, None, |files| {
            make_new(files, &at.folder, new, replaces, |new| {
                let named = files.add_name(&from.folder, &name, &at.folder, new);
                match named {
                    Ok(()) => return Ok(None),
                    Err(e) if e.raw_os_error() == Some(libc::EEXIST) => return Err(e),
                    // Too many names, or none but one.
                    Err(_) => {}
                }
                let old = files.open(&from.folder, &name)?;
                let facts = files.facts_of(Held::File(&old))?;
                Ok(Some((files.create(&at.folder, new, facts.mode & 0o777)?, old, facts)))
            })
        })?;
        let Some((copies, name)) = made else { return Ok(()) };
        self.came_out(goal, path, new, &name);
        let Some((file, old, facts)) = copies else {
            self.count();
            return Ok(());
        };
        self.not_kept(vec![NotKept::Names]);
        let (at, path, changed) = (Arc::clone(at), path.to_owned(), Some(facts.seen.modified.0));
        let mut copy = Open { at, name, path, file, size: 0, written: 0, changed };
        loop {
            self.listen()?;
            let at = copy.size;
            let piece = self.tried(shown, None, |files| {
                let mut piece = vec![0; PIECE_MAX];
                let read = files.read(&old, at, &mut piece)?;
                piece.truncate(read);
                Ok(piece)
            })?;
            let Some(piece) = piece else {
                let _ = self.files.remove(&copy.at.folder, &copy.name);
                return Ok(());
            };
            if piece.is_empty() {
                return self.end_file(goal, copy, None);
            }
            if !self.write_more(goal, &mut copy, &piece)? {
                return Ok(());
            }
        }
    }

    /// Takes that what has the `path` in the archive was made as `name`,
    /// though it was to be `wanted`.
    fn came_out(&self, goal: &mut Goal<F>, path: &str, wanted: &str, name: &str) {
        goal.made.insert(self.hash(path));
        if name != wanted {
            goal.renamed.insert(path.to_owned(), name.to_owned());
        }
    }

    /// `name` as the drive takes it.
    fn name_for(&mut self, goal: &Goal<F>, name: &str) -> String {
        self.drive(&goal.top).names.instead(name).unwrap_or_else(|| name.to_owned())
    }

    /// The folder that `folders` lead to from the top, each made where it is
    /// not there yet; none when what is `shown` is left out for one.
    fn way_to(&mut self, goal: &mut Goal<F>, folders: &[&str], shown: &str) -> Done<Option<At<F>>> {
        let known = goal.chain.iter().zip(folders).take_while(|((name, _), part)| name == *part);
        let known = known.count();
        goal.chain.truncate(known);
        for part in folders.get(known..).unwrap_or_default() {
            let at = Arc::clone(goal.chain.last().map_or(&goal.top, |(_, at)| at));
            let name = self.name_for(goal, part);
            let entered = self.tried(shown, None, |files| {
                match files.make_folder(&at.folder, &name, 0o777) {
                    Err(e) if e.raw_os_error() != Some(libc::EEXIST) => return Err(e),
                    _ => {}
                }
                match files.facts(&at.folder, &name)? {
                    Some(facts) if facts.kind != Kind::Folder => Err(because(Why::Taken)),
                    _ => {
                        let folder = files.enter(&at.folder, &name)?;
                        let facts = files.facts_of(Held::Folder(&folder))?;
                        Ok((folder, facts))
                    }
                }
            })?;
            let Some((folder, facts)) = entered else { return Ok(None) };
            let path = at.path_of(&name);
            goal.chain.push(((*part).to_owned(), Arc::new(Place::new(folder, path, &facts))));
        }
        Ok(Some(Arc::clone(goal.chain.last().map_or(&goal.top, |(_, at)| at))))
    }

    /// Writes more of a file. False when it is left out.
    fn write_more(&mut self, goal: &mut Goal<F>, open: &mut Open<F>, bytes: &[u8]) -> Done<bool> {
        let count = bytes.len() as u64;
        // A hole counts too: it has its size.
        goal.bytes.0 = goal.bytes.0.saturating_add(count);
        goal.unsaved += count;
        let shown = file_work::join(&goal.path, &open.path);
        for grain in bytes.chunks(GRAIN) {
            let at = open.size;
            open.size += grain.len() as u64;
            if grain.iter().all(|&byte| byte == 0) {
                continue;
            }
            if self.tried(&shown, None, |files| files.write(&open.file, at, grain))?.is_none() {
                let _ = self.files.remove(&open.at.folder, &open.name);
                return Ok(false);
            }
            open.written = open.size;
        }
        Ok(true)
    }

    /// Finishes a file, or takes it away again if it did not all come.
    fn end_file(&mut self, goal: &Goal<F>, open: Open<F>, how: Option<Failed>) -> Done<()> {
        let Open { at, name, path, file, size, written, changed } = open;
        let shown = file_work::join(&goal.path, &path);
        if let Some(why) = how {
            self.leave(&shown, None, trouble(why));
            let _ = self.files.remove(&at.folder, &name);
            return Ok(());
        }
        let done = self.tried(&shown, None, |files| {
            if written < size {
                files.set_size(&file, size)?;
            }
            let Some(changed) = changed else { return Ok(()) };
            let facts = files.facts_of(Held::File(&file))?;
            let time = Moment(changed, 0);
            let mode = facts.mode & 0o777;
            let lists = ListsFrom::Folder;
            let dress = Dress { mode, owner: None, lists, accessed: time, modified: time };
            files.dress(None, Held::File(&file), &dress).map(|_| ())
        })?;
        if done.is_none() {
            let _ = self.files.remove(&at.folder, &name);
        } else {
            self.count();
        }
        Ok(())
    }

    /// Gives the folders their rights and times, the inner ones first: what
    /// is made in one changes when it was changed.
    fn dress_folders(&mut self, goal: &Goal<F>) -> Done<()> {
        let mut folders: Vec<_> = goal.folders.iter().collect();
        folders.sort_unstable_by(|one, other| other.0.cmp(&one.0));
        for (path, mode, changed) in folders {
            self.listen()?;
            let names: Vec<String> =
                path.split('/').map(|name| self.name_for(goal, name)).collect();
            let shown = file_work::join(&goal.path, path);
            self.tried(&shown, None, |files| {
                let mut inner: Option<F::Folder> = None;
                for name in &names {
                    inner = Some(files.enter(inner.as_ref().unwrap_or(&goal.top.folder), name)?);
                }
                let Some(folder) = &inner else { return Ok(()) };
                let facts = files.facts_of(Held::Folder(folder))?;
                let time = changed.map(|changed| Moment(changed, 0));
                // The umask holds, and nobody is locked out of their own.
                let mode = goal.mode(*mode).map_or(0o777, |mode| mode | 0o700);
                let rights = facts.mode & 0o777 & mode;
                let mode = rights | facts.mode & 0o2000;
                let (accessed, modified) =
                    time.map_or((facts.accessed, facts.seen.modified), |time| (time, time));
                let lists = ListsFrom::Folder;
                let dress = Dress { mode, owner: None, lists, accessed, modified };
                files.dress(None, Held::Folder(folder), &dress).map(|_| ())
            })?;
        }
        Ok(())
    }

    /// Gives what came out its name in `into`: the folder `part`, or the
    /// one thing in it. Nothing, if nothing came out and there is more
    /// `left` out than there was.
    fn finish(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        (into, part, to): (&At<F>, &str, &mut To),
        goal: &Goal<F>,
        left: usize,
    ) -> Done<()> {
        let archive = from.path_of(name);
        let (top, wanted) = (&goal.top.folder, &goal.path);
        let looked = self.tried(&archive, Some(wanted), |files| {
            let names = files.names(top)?;
            let only = match &names[..] {
                [name] => files.facts(top, name)?.map(|facts| (name.clone(), facts.kind)),
                _ => None,
            };
            Ok((names.is_empty(), only))
        })?;
        let Some((is_empty, only)) = looked else { return Ok(()) };
        if is_empty && self.open.left.len() > left {
            return Ok(());
        }
        if self.drive(into).is_fleeting()
            && self.tried(&archive, Some(wanted), |files| files.write_out(&into.folder))?.is_none()
        {
            return Ok(());
        }
        // A link that comes out by itself would lead elsewhere.
        let only = only.filter(|(_, kind)| *kind != Kind::Link && !goal.leads_up);
        let kind = only.as_ref().map_or(Kind::Folder, |(_, kind)| *kind);
        if let Some((name, _)) = &only {
            to.name.clone_from(name);
        }
        let give = |files: &F, folder: &F::Folder, new: &str| match &only {
            Some((name, _)) => files.rename(top, name, folder, new),
            None => files.rename(folder, part, folder, new),
        };
        let as_made = Facts { seen: facts.seen, ..nothing(kind) };
        if self.take_name((from, name, &as_made), into, to, &give)? != Taken::Yes {
            return Ok(());
        }
        let path = into.path_of(&to.name);
        // What was left out has its place in what there is now.
        let base = if only.is_some() { into.path.clone() } else { path.clone() };
        for left in self.open.left.iter_mut().skip(left).filter(|left| left.to.is_none()) {
            if let Some(rest) = left.path.strip_prefix(&**wanted) {
                left.path = file_work::join(&base, rest.trim_start_matches('/'));
            }
        }
        self.given.insert(self.hash(&path), self.hash(&archive));
        self.talk.say(Report::Named { path: archive, to: path.clone() });
        if let Some(seen) = self.seen_at(&path) {
            self.note(Step::Made { path, seen });
        }
        Ok(())
    }
}
