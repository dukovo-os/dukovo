// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Packing files into an archive (ADR 1229). The files are read and the
//! archive is written here, and [`crate::pack`] does what is between.
//!
//! The archive has the name of what is half done until it is whole. A file
//! that cannot be read is left out of it, and nothing of that file stays in
//! it. Only when nothing was left out do the files go to the Trash, if the
//! person wants that.

use std::collections::HashSet;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use file_work::archive::Pack;
use file_work::names;
use file_work::plan::{Item, Moment, Step};
use file_work::said::{Report, Why};
use file_work::{join, split};

use super::copy::{Taken, To};
use super::{At, DEPTH_MAX, Done, Job, Next};
use crate::files::{Dress, Facts, Files, Held, Kind, ListsFrom};
use crate::pack::{Archive, Entry, What, Write};
use crate::talk::Talk;
use crate::why::{because, why};

/// How often the job looks whether somebody said something while the threads
/// pack.
const LISTEN: Duration = Duration::from_millis(50);
/// How much of a large file is read at once.
const READ: usize = if cfg!(test) { 8 } else { 1 << 20 };
/// How many bytes a drive that can be taken out holds in memory before they
/// are written out and count.
const HOLDS: u64 = if cfg!(test) { 64 } else { 64 << 20 };
/// How often a file is read that somebody changes meanwhile.
const TRIES: usize = 3;

/// The archive that is being written.
struct Going<F: Files> {
    archive: Archive,
    file: F::File,
    into: At<F>,
    /// The path it is to have.
    path: String,
    /// Its own numbers, since it may be in a folder that goes in.
    id: (u64, u64),
    /// Who may read all that is in it.
    mode: u32,
    /// How much was done before it.
    before: (u64, u64),
    is_fleeting: bool,
    /// The bytes that are not written out yet, on a drive that can go.
    unsaved: u64,
}

/// Why a large file is not in the archive.
enum Fault {
    Io(io::Error),
    /// It was changed while it was read.
    Changed,
    /// The archive itself could not be written.
    Archive,
}

/// Reads the file `name` in `folder` whole, of which it is known that it is
/// the one with `facts` and small; none if somebody changes it meanwhile.
fn read_whole<F: Files>(
    files: &F,
    folder: &F::Folder,
    name: &str,
    facts: &Facts,
) -> io::Result<Option<(Facts, Vec<u8>)>> {
    let file = files.open(folder, name)?;
    let begun = files.facts_of(Held::File(&file))?;
    if begun.kind != Kind::File || begun.id() != facts.id() || begun.seen.size > facts.seen.size {
        return Ok(None);
    }
    let mut bytes = vec![0; begun.seen.size as usize];
    let mut at = 0;
    while at < bytes.len() {
        match files.read(&file, at as u64, &mut bytes[at..])? {
            0 => return Ok(None),
            read => at += read,
        }
    }
    let is_same = files.facts_of(Held::File(&file))?.seen == begun.seen;
    Ok(is_same.then_some((begun, bytes)))
}

/// How the archive is to be, with nothing but its mode changed.
fn dress(mode: u32, now: &Facts) -> Dress {
    let (accessed, modified) = (now.accessed, now.seen.modified);
    Dress { mode, owner: None, lists: ListsFrom::Folder, accessed, modified }
}

fn entry(path: String, what: What, facts: &Facts) -> Entry {
    let Moment(changed, _) = facts.seen.modified;
    Entry { path, what, mode: facts.mode, owner: facts.owner, changed }
}

impl<F: Files, T: Talk> Job<'_, F, T> {
    /// Packs `items` into the archive that is where they go.
    pub(super) fn pack(&mut self, items: &[Item], how: &Pack) -> Done<()> {
        let Some(first) = items.first() else { return Ok(()) };
        let packed =
            if self.is_packed(first) { Some(items.to_vec()) } else { self.pack_all(items, how)? };
        for item in packed.into_iter().flatten().filter(|_| how.throw) {
            self.listen()?;
            self.trash_item(&item)?;
        }
        Ok(())
    }

    /// Whether the archive is whole already: an earlier run said that it has
    /// this very name, or an earlier round gave it one before a drive went.
    fn is_packed(&mut self, first: &Item) -> bool {
        let Some(to) = first.to.as_deref() else { return false };
        if self.plan.going_on && !first.free {
            return self.facts_at(to).is_some();
        }
        let Some((folder, _)) = split(to).filter(|_| self.again) else { return false };
        let Ok(into) = self.place(folder) else { return false };
        let names = self.files.names(&into.folder).unwrap_or_default();
        names.iter().any(|name| self.is_own(&into.path_of(name), &first.path))
    }

    /// Writes the archive, and gives the items as they went in. None if it is
    /// not there in the end, or if something was left out of it.
    fn pack_all(&mut self, items: &[Item], how: &Pack) -> Done<Option<Vec<Item>>> {
        let Some(first) = items.first() else { return Ok(None) };
        let Some((into, mut to)) = self.target(first)? else { return Ok(None) };
        let path = into.path_of(&to.name);
        let password = match &how.password {
            None if how.locked => Some(self.ask_password(&path, false)?),
            password => password.clone(),
        };
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let threads = if cfg!(test) { 1 } else { threads };
        let archive = self.tried(&path, None, |_| {
            Archive::new(how.format, password.as_ref().map(|password| &*password.0), threads)
        })?;
        let Some(archive) = archive else { return Ok(None) };
        let left = (self.open.left.len(), self.open.left_more);
        let Some((part, file, made)) = self.make_archive(&into, &to, &path)? else {
            return Ok(None);
        };
        let mut going = Going {
            archive,
            file,
            id: made.id(),
            path,
            mode: made.mode,
            before: (self.pace.done, self.pace.bytes),
            is_fleeting: self.drive(&into).is_fleeting(),
            into,
            unsaved: 0,
        };
        let named = self.pack_items(&mut going, items).and_then(|packed| {
            // With nothing in it, it would only say that something went.
            let packed = packed.filter(|_| going.archive.laid().things > 0);
            let Some(packed) = packed else { return Ok(None) };
            Ok(self.name_archive(&going, &part, &mut to)?.then_some(packed))
        });
        if !matches!(named, Ok(Some(_))) {
            self.drop_copy(&going.into, &part);
        }
        let Some(packed) = named? else { return Ok(None) };
        let (path, of) = (going.into.path_of(&to.name), &first.path);
        self.given.insert(self.hash(&path), self.hash(of));
        let is_whole = left == (self.open.left.len(), self.open.left_more);
        if is_whole || !how.throw {
            // An earlier run that said this had everything in the archive.
            self.talk.say(Report::Named { path: of.clone(), to: path.clone() });
        }
        if let Some(seen) = self.seen_at(&path) {
            self.note(Step::Made { path, seen });
        }
        // The files go only once the archive has its name for good.
        let goes_on = is_whole && how.throw && self.save_archive(&mut going)?;
        Ok(goes_on.then_some(packed))
    }

    /// Makes the file that the archive is written to, and gives its name for
    /// now, and what a new file is here.
    fn make_archive(
        &mut self,
        into: &At<F>,
        to: &To,
        path: &str,
    ) -> Done<Option<(String, F::File, Facts)>> {
        let part = names::part(&to.name, self.plan.mark, self.files.random());
        self.will_change(into);
        self.parts.push((into.path.clone(), part.clone()));
        let made = self.tried(path, None, |files| {
            let file = files.create(&into.folder, &part, 0o666)?;
            let made = files.facts_of(Held::File(&file))?;
            // Until it is whole, nobody but the person reads it.
            files.dress(None, Held::File(&file), &dress(0o600, &made))?;
            Ok((file, made))
        })?;
        if made.is_none() {
            self.drop_copy(into, &part);
        }
        Ok(made.map(|(file, made)| (part, file, made)))
    }

    /// Puts `items` in the archive and ends it. Gives them as they went in;
    /// none when it could not be written.
    fn pack_items(&mut self, going: &mut Going<F>, items: &[Item]) -> Done<Option<Vec<Item>>> {
        let mut packed = Vec::with_capacity(items.len());
        let mut taken: HashSet<String> = HashSet::new();
        for item in items {
            let Some((from, name, facts)) = self.source(item)? else { continue };
            // What comes from several folders may have one name twice.
            let mut new = name.clone();
            while !taken.insert(new.clone()) {
                new = names::next(&new, facts.kind == Kind::Folder);
            }
            if !self.pack_one(going, (&from, &name, &facts), new, 0)? {
                return Ok(None);
            }
            packed.push(Item { seen: Some(facts.seen), to: None, ..item.clone() });
        }
        going.archive.finish();
        while !going.archive.is_empty() {
            if !self.lay_piece(going)? {
                return Ok(None);
            }
        }
        let (writes, size) = match going.archive.close() {
            Ok(closed) => closed,
            Err(e) => {
                self.leave(&going.path, None, why(&e));
                return Ok(None);
            }
        };
        if !self.write_to(going, &writes)? {
            return Ok(None);
        }
        self.count_packed(going);
        let ended = self.tried(&going.path, None, |files| {
            // A file that was taken back may have reached further.
            files.set_size(&going.file, size)?;
            let facts = files.facts_of(Held::File(&going.file))?;
            files.dress(None, Held::File(&going.file), &dress(going.mode, &facts)).map(|_| ())
        })?;
        let is_there = ended.is_some() && self.save_archive(going)?;
        Ok(is_there.then_some(packed))
    }

    /// Puts `name` in `from` in the archive as `path`, with all in it. False
    /// when the archive could not be written.
    fn pack_one(
        &mut self,
        going: &mut Going<F>,
        (from, name, facts): (&At<F>, &str, &Facts),
        path: String,
        depth: usize,
    ) -> Done<bool> {
        self.listen()?;
        let here = from.path_of(name);
        self.pace.at(&here);
        match facts.kind {
            // The archive is in a folder that goes into it.
            Kind::File if facts.id() == going.id => return Ok(true),
            Kind::File => return self.pack_file(going, (from, name, facts), path),
            Kind::Link => {
                let target = self.tried(&here, None, |files| files.target(&from.folder, name))?;
                let Some(target) = target else { return Ok(true) };
                going.archive.put(entry(path, What::Link(target), facts), &[]);
            }
            Kind::Special => self.leave(&here, None, Why::Special),
            Kind::Folder if depth >= DEPTH_MAX => self.leave(&here, None, Why::TooDeep),
            Kind::Folder => {
                let entered = self.enter(from, name, Some(facts.id()))?;
                let Some((folder, facts)) = entered else { return Ok(true) };
                let names = self.tried(&here, None, |files| files.names(&folder.folder))?;
                let Some(names) = names else { return Ok(true) };
                going.archive.put(entry(path.clone(), What::Folder, &facts), &[]);
                let folder = Arc::new(folder);
                for name in names {
                    let inner = folder.path_of(&name);
                    let there =
                        self.tried(&inner, None, |files| files.facts(&folder.folder, &name))?;
                    // What is gone by now is no longer in the folder.
                    let Some(Some(facts)) = there else { continue };
                    let path = join(&path, &name);
                    if !self.pack_one(going, (&folder, &name, &facts), path, depth + 1)? {
                        return Ok(false);
                    }
                }
            }
        }
        self.lay_when_full(going)
    }

    fn pack_file(
        &mut self,
        going: &mut Going<F>,
        (from, name, facts): (&At<F>, &str, &Facts),
        path: String,
    ) -> Done<bool> {
        let here = from.path_of(name);
        let mut facts = *facts;
        for _ in 0..TRIES {
            if facts.seen.size <= going.archive.small() {
                let read =
                    self.tried(&here, None, |files| read_whole(files, &from.folder, name, &facts))?;
                let Some(read) = read else { return Ok(true) };
                if let Some((facts, bytes)) = read {
                    going.mode &= facts.mode | 0o600;
                    going.archive.put(entry(path, What::File, &facts), &bytes);
                    return self.lay_when_full(going);
                }
            } else {
                match self.pack_large(going, (from, name, &facts), &path)? {
                    Ok(()) => {
                        going.mode &= facts.mode | 0o600;
                        return Ok(true);
                    }
                    Err(fault) => {
                        going.archive.take_back();
                        self.count_packed(going);
                        match fault {
                            Fault::Archive => return Ok(false),
                            Fault::Changed => {}
                            Fault::Io(e) => match self.failed(&here, None, &e)? {
                                Next::Retry => {}
                                Next::LeftOut => return Ok(true),
                            },
                        }
                    }
                }
            }
            // It is another one now, or somebody writes to it.
            let there = self.tried(&here, None, |files| files.facts(&from.folder, name))?;
            match there {
                Some(Some(now)) if now.kind == Kind::File => facts = now,
                Some(Some(_)) => break,
                Some(None) => {
                    self.leave(&here, None, Why::Missing);
                    return Ok(true);
                }
                None => return Ok(true),
            }
        }
        self.leave(&here, None, Why::Changed);
        Ok(true)
    }

    /// Puts a file in the archive a piece at a time.
    fn pack_large(
        &mut self,
        going: &mut Going<F>,
        (from, name, facts): (&At<F>, &str, &Facts),
        path: &str,
    ) -> Done<Result<(), Fault>> {
        let begin = || {
            let file = self.files.open(&from.folder, name)?;
            let begun = self.files.facts_of(Held::File(&file))?;
            Ok((file, begun))
        };
        let (file, begun) = match begin() {
            Ok(begun) => begun,
            Err(e) => return Ok(Err(Fault::Io(e))),
        };
        if begun.kind != Kind::File || begun.id() != facts.id() {
            return Ok(Err(Fault::Changed));
        }
        let size = begun.seen.size;
        going.archive.begin_large(entry(path.to_owned(), What::File, &begun), size);
        let mut buffer = vec![0; usize::try_from(size).unwrap_or(READ).min(READ)];
        let mut at = 0;
        while at < size {
            self.listen()?;
            let most = buffer.len().min(usize::try_from(size - at).unwrap_or(usize::MAX));
            match self.files.read(&file, at, &mut buffer[..most]) {
                Ok(0) => return Ok(Err(Fault::Changed)),
                Ok(read) => {
                    going.archive.more(&buffer[..read]);
                    at += read as u64;
                }
                Err(e) => return Ok(Err(Fault::Io(e))),
            }
            if !self.lay_when_full(going)? {
                return Ok(Err(Fault::Archive));
            }
        }
        match self.files.facts_of(Held::File(&file)) {
            Ok(now) if now.seen == begun.seen => {}
            Ok(_) => return Ok(Err(Fault::Changed)),
            Err(e) => return Ok(Err(Fault::Io(e))),
        }
        going.archive.end();
        if self.lay_when_full(going)? { Ok(Ok(())) } else { Ok(Err(Fault::Archive)) }
    }

    /// Lays pieces down as long as there are as many as may wait. False when
    /// the archive could not be written.
    fn lay_when_full(&mut self, going: &mut Going<F>) -> Done<bool> {
        while going.archive.is_full() {
            if !self.lay_piece(going)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Waits for the next piece and writes it.
    fn lay_piece(&mut self, going: &mut Going<F>) -> Done<bool> {
        let writes = loop {
            if let Some(writes) = going.archive.lay(LISTEN) {
                break writes;
            }
            self.listen()?;
        };
        if !self.write_to(going, &writes)? {
            return Ok(false);
        }
        going.unsaved += writes.iter().map(|(_, bytes)| bytes.len() as u64).sum::<u64>();
        if !going.is_fleeting {
            self.count_packed(going);
        } else if going.unsaved >= HOLDS {
            return self.save_archive(going);
        }
        Ok(true)
    }

    /// Has the archive written out, so that no power cut takes what counts.
    fn save_archive(&mut self, going: &mut Going<F>) -> Done<bool> {
        let into = Arc::clone(&going.into);
        let path = going.path.clone();
        if self.tried(&path, None, |files| files.write_out(&into.folder))?.is_none() {
            return Ok(false);
        }
        going.unsaved = 0;
        self.count_packed(going);
        Ok(true)
    }

    /// Takes what is in the archive as done.
    fn count_packed(&mut self, going: &Going<F>) {
        let laid = going.archive.laid();
        self.pace.done = going.before.0 + laid.things;
        self.pace.bytes = going.before.1 + laid.bytes;
        self.went_on();
    }

    fn write_to(&mut self, going: &Going<F>, writes: &[Write]) -> Done<bool> {
        for (at, bytes) in writes {
            let written =
                self.tried(&going.path, None, |files| files.write(&going.file, *at, bytes))?;
            if written.is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Gives the archive its name. False when it gets none.
    fn name_archive(&mut self, going: &Going<F>, part: &str, to: &mut To) -> Done<bool> {
        let into = &going.into;
        let made = self.tried(&going.path, None, |files| {
            files.facts(&into.folder, part)?.ok_or_else(|| because(Why::Missing))
        })?;
        let Some(made) = made else { return Ok(false) };
        let give =
            |files: &F, folder: &F::Folder, new: &str| files.rename(folder, part, folder, new);
        to.free = true;
        Ok(self.take_name((into, part, &made), into, to, &give)? == Taken::Yes)
    }
}
