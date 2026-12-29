// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Copies. A file is written beside its place and named at the end; files
//! are gathered in a batch, so that small ones are written several at once
//! where that is quicker, and a drive that can be taken out is written out
//! once for many.

use std::collections::VecDeque;
use std::collections::hash_map::Entry;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use file_work::plan::{Item, Moment, Seen, Step};
use file_work::said::{NotKept, Report, Why};
use file_work::{names, snapshots, split};

use super::clashes::{InTheWay, Over};
use super::handed::{Gets, as_new};
use super::moves::How;
use super::{At, DEPTH_MAX, Done, Halt, Job, Next, Place};
use crate::files::{Ahead, Dress, Facts, Files, Held, Kind, Lists, ListsFrom, NewRights};
use crate::talk::Talk;
use crate::why::{because, is_unsupported};

// The model of the tests has files of a few bytes, and all of these limits
// are to be met.

/// How much is read and written at once: between two pieces a job hears
/// what the person says.
const PIECE: usize = if cfg!(test) { 8 } else { 1 << 20 };
/// What is looked at when a file has holes: a hole is kept where this much
/// is empty.
const GRAIN: usize = if cfg!(test) { 4 } else { 64 << 10 };
/// Files up to this size are copied together.
const SMALL: u64 = if cfg!(test) { 16 } else { 1 << 20 };
/// How many at once, where threads wait for the drive.
const AT_ONCE: usize = 4;
/// Of how many batches one is copied by one thread, to see whether it waits.
const LOOK_EVERY: u32 = if cfg!(test) { 3 } else { 12 };
/// How many small files, or bytes of them, wait to be copied together.
const TOGETHER: (usize, u64) = if cfg!(test) { (3, 40) } else { (64, 16 << 20) };
/// How many files or bytes a drive that can be taken out holds in memory
/// before they are written out and named.
const HOLDS: (usize, u64) = if cfg!(test) { (4, 64) } else { (1024, 64 << 20) };
/// How many folders are held open for the files in a batch.
const FOLDERS: usize = if cfg!(test) { 2 } else { 32 };

/// The name something is to have.
#[derive(Clone, Debug)]
pub(super) struct To {
    pub(super) name: String,
    /// Whether the next free name is taken when this one is in use.
    pub(super) free: bool,
    /// What happens to what has the name.
    pub(super) over: Over,
    /// Whether the folder it goes to is the job's own, so that the step
    /// which made that covers it.
    pub(super) covered: bool,
    /// Whether a folder is made with nothing in it ([`Item::alone`]).
    pub(super) alone: bool,
}

impl To {
    pub(super) fn new(name: impl Into<String>) -> To {
        To { name: name.into(), free: false, over: Over::Nothing, covered: false, alone: false }
    }
}

/// What came of giving a file its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Taken {
    /// It has it.
    Yes,
    /// It was left out, or waits for the person's answer.
    No,
    /// The two folders are on different filesystems.
    Apart,
}

/// Whether the way to a name is clear.
enum Way {
    /// Nothing has the name, or it is to be replaced.
    Clear,
    /// Two folders become one.
    Into,
    /// There is nothing to do, or nothing yet.
    Shut,
}

/// The copy of a file with several names.
pub(super) struct Twin {
    /// Its path; empty until it has its name.
    path: String,
    /// The old file as it was copied.
    seen: Seen,
}

/// A file on its way.
struct Part<F: Files> {
    from: At<F>,
    name: String,
    facts: Facts,
    into: At<F>,
    to: To,
    gets: Gets,
    /// Whether the two can share their data.
    shares: bool,
    /// Whether each file is saved by itself where it goes.
    saves: bool,
    /// The name it has there until it is whole.
    part: String,
    /// What it was as it was copied; none while it is not.
    copied: Option<Copied>,
    /// Whether the copy was read back, and is the same.
    checked: bool,
}

impl<F: Files> Part<F> {
    /// The file whose place it takes, with its access lists, if it is an
    /// earlier version of that.
    fn present(&self, files: &F) -> io::Result<Option<(Facts, Lists)>> {
        let takes_its_place = self.to.over != Over::Nothing;
        if !takes_its_place || !snapshots::is_version(&self.from.path_of(&self.name)) {
            return Ok(None);
        }
        let (folder, name) = (&self.into.folder, &self.to.name);
        let there = files.facts(folder, name)?.filter(|there| there.kind == Kind::File);
        there.map(|there| Ok((there, files.lists(folder, name)?))).transpose()
    }
}

/// Has something get a name in a folder that nothing there has.
type Give<'a, F> = dyn Fn(&F, &<F as Files>::Folder, &str) -> io::Result<()> + 'a;

/// What came of copying a file's content.
struct Copied {
    /// The old file as it was read.
    seen: Seen,
    not_kept: Vec<NotKept>,
}

/// A folder the job made, whose rights and times are set once all that goes
/// in it is there.
struct Made<F: Files> {
    from: At<F>,
    at: At<F>,
    dress: Dress,
}

enum End<F: Files> {
    Name(Box<Part<F>>),
    Dress(Made<F>),
}

/// What waits to be copied, written out or named.
pub(super) struct Batch<F: Files> {
    ends: VecDeque<End<F>>,
    /// The filesystem all of it goes to.
    dev: u64,
    /// Whether that can be taken out.
    fleeting: bool,
    /// How many files at the end are not copied yet, and their bytes.
    uncopied: (usize, u64),
    /// How many bytes were written since the drive was written out.
    written: u64,
    folders: usize,
}

impl<F: Files> Default for Batch<F> {
    fn default() -> Batch<F> {
        let ends = VecDeque::new();
        Batch { ends, dev: 0, fleeting: false, uncopied: (0, 0), written: 0, folders: 0 }
    }
}

impl<F: Files> Batch<F> {
    pub(super) fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }
}

/// How many threads copy a batch of small files.
///
/// Several are quicker while each waits for the drive. With the files in
/// memory they would wait for one another, as names are made in a folder one
/// after the other: that takes as long as one thread does, and twice the
/// processor's time.
#[derive(Debug, Default)]
pub(super) struct Crew {
    /// Whether the last batch that one thread copied had it wait.
    waits: bool,
    /// How many batches were copied since.
    since: u32,
}

impl Crew {
    /// How many are to copy the next batch.
    fn next(&mut self) -> usize {
        self.since += 1;
        if self.waits && self.since < LOOK_EVERY { AT_ONCE } else { 1 }
    }

    /// Takes that one thread copied a batch in `took` and worked for
    /// `worked` of it.
    fn saw(&mut self, took: Duration, worked: Duration) {
        *self = Crew { waits: worked < took * 3 / 4, since: 0 };
    }
}

/// A folder that is being copied.
pub(super) struct Coming<F: Files> {
    from: At<F>,
    /// The names in it that are still to come, the next one last.
    names: Vec<String>,
}

/// Why a file's content was not copied.
enum Fault {
    Io(io::Error),
    /// It was changed while it was read.
    Changed,
    Halt(Halt),
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Fault {
        Fault::Io(error)
    }
}

impl<F: Files, T: Talk> Job<'_, F, T> {
    pub(super) fn copy_item(&mut self, item: &Item) -> Done<()> {
        let Some((from, name, facts)) = self.source(item)? else { return Ok(()) };
        let Some((into, mut to)) = self.target(item)? else { return Ok(()) };
        to.alone = item.alone;
        // On a drive to which capitals are one, that name may be another.
        let is_itself = !to.free && facts.kind == Kind::Folder && {
            let there = self.files.facts(&into.folder, &to.name).ok().flatten();
            there.is_some_and(|there| there.id() == facts.id())
        };
        if is_itself || self.is_into(&facts, &into) {
            self.leave(&item.path, item.to.as_deref(), Why::IntoItself);
            return Ok(());
        }
        let before = self.open.left.len();
        self.copy(&from, &name, facts, &into, to)?;
        if item.alone {
            // Trying again what was left out copies it with all that is in
            // it, so a folder that was to be alone is not tried by itself.
            self.open.left.iter_mut().skip(before).for_each(|left| left.to = None);
        }
        Ok(())
    }

    /// Copies `name` in `from`, with all in it, to `into`.
    pub(super) fn copy(
        &mut self,
        from: &At<F>,
        name: &str,
        facts: Facts,
        into: &At<F>,
        to: To,
    ) -> Done<()> {
        let path = from.path_of(name);
        self.pace.at(&path);
        if !self.is_trusted(&facts) {
            self.leave(&path, Some(&into.path_of(&to.name)), Why::Changed);
            return Ok(());
        }
        let Some(mut gets) = self.gets(&path, from, into)? else { return Ok(()) };
        if to.alone {
            // It has who may see into it from what it is a copy of, not from
            // the folder that it comes back into.
            (gets.handed, gets.instead) = (None, into.handed().is_some());
        }
        match facts.kind {
            Kind::Folder => self.copy_folder(from, name, facts, (into, gets), to),
            Kind::File => self.copy_file(from, name, facts, (into, gets), to),
            Kind::Link => self.copy_link(from, name, &facts, (into, gets), to),
            Kind::Special => {
                self.leave(&path, None, Why::Special);
                Ok(())
            }
        }
    }

    fn copy_folder(
        &mut self,
        from: &At<F>,
        name: &str,
        facts: Facts,
        (into, gets): (&At<F>, Gets),
        mut to: To,
    ) -> Done<()> {
        let path = from.path_of(name);
        let why = if self.chain.len() >= DEPTH_MAX {
            Some(Why::TooDeep)
        } else if self.chain.contains(&facts.id()) {
            Some(Why::IntoItself)
        } else {
            None
        };
        if let Some(why) = why {
            self.leave(&path, Some(&into.path_of(&to.name)), why);
            return Ok(());
        }
        // Looked into before anything is made for it.
        let Some((source, _)) = self.enter(from, name, Some(facts.id()))? else { return Ok(()) };
        let source = Arc::new(source);
        let names = if to.alone {
            Some(Vec::new())
        } else {
            self.tried(&path, None, |files| files.names(&source.folder))?
        };
        let Some(names) = names else { return Ok(()) };
        let made = match self.clear_way((from, name, &facts), into, &mut to)? {
            Way::Shut => return Ok(()),
            Way::Into => {
                to.name = self.known_name(into, &to.name);
                false
            }
            Way::Clear => {
                let make = |files: &F, folder: &F::Folder, new: &str| {
                    files.make_folder(folder, new, 0o700)
                };
                if self.take_name((from, name, &facts), into, &mut to, &make)? != Taken::Yes {
                    return Ok(());
                }
                // Should the drive go now, this job made it all the same.
                let goal = self.hash(&into.path_of(&to.name));
                self.given.insert(goal, self.hash(&path));
                self.unnoted.insert(goal);
                if to.free && self.chain.is_empty() && !self.undoing() {
                    let (path, to) = (path.clone(), into.path_of(&to.name));
                    self.talk.say(Report::Named { path, to, sum: None });
                }
                true
            }
        };
        let entered = self.enter(into, &to.name, None);
        if made && !matches!(entered, Ok(Some(_))) {
            // It is empty, and nothing would say that this job made it.
            if self.files.remove_folder(&into.folder, &to.name).is_ok() {
                self.given.remove(&self.hash(&into.path_of(&to.name)));
            }
        }
        let Some((at, there)) = entered? else { return Ok(()) };
        // One that an earlier try of this job made is its own too, and what
        // another item adds to one is covered by the step that made it.
        let own = made || self.is_own(&at.path, &path);
        let goal = self.hash(&at.path);
        let covered = to.covered || self.given.contains_key(&goal) && !self.is_said(&at.path);
        if !own && let Some(keeper) = self.closed(&at.path) {
            self.leave(&path, Some(&at.path), Why::Kept(keeper));
            return Ok(());
        }
        let unnoted = self.unnoted.remove(&goal);
        let covered = covered || unnoted && !to.alone;
        if self.given.get(&goal) != Some(&self.hash(&path)) {
            self.joined.insert(goal);
        }
        // What a job as root makes belongs to whoever has the folder that
        // it goes to, however deep it is.
        let owner = if own { into.owner } else { at.owner };
        let all = own.then(|| gets.clone());
        let at = Arc::new(Place { owner, fresh: made, gets: all, ..at });
        if self.carrying {
            let how = if own { How::Made } else { How::There };
            let has_others = gets.handed.is_some() || into.closes();
            self.goals.entry(into.id.0).or_insert_with(|| Arc::clone(into));
            self.note_carried(&path, facts.seen, &to.name, how, has_others);
        } else if unnoted && !to.covered {
            let (path, seen) = (at.path.clone(), there.seen);
            // What is put into one that was made alone has steps of its own.
            self.note(if to.alone { Step::New { path, seen } } else { Step::Made { path, seen } });
        }
        self.chain.push(at.id);
        let done = self.copy_all(&source, names, &at, covered);
        self.chain.pop();
        self.pace.done += u64::from(done.is_ok());
        if own {
            // That what is made in it goes to its group it has from the
            // folder it is in.
            let mut dress = self.rules().dress(&facts, into, &gets, None);
            dress.mode |= there.mode & 0o2000;
            if to.alone {
                // What comes into it is still to be written there.
                dress.mode |= 0o700;
            }
            self.batch.folders += 1;
            self.batch.ends.push_back(End::Dress(Made { from: source, at, dress }));
        }
        done?;
        // One made alone has its rights before what comes into it is copied,
        // which what it hands down depends on.
        if self.batch.folders >= FOLDERS || to.alone { self.flush() } else { Ok(()) }
    }

    fn copy_all(
        &mut self,
        from: &At<F>,
        mut names: Vec<String>,
        at: &At<F>,
        covered: bool,
    ) -> Done<()> {
        names.reverse();
        self.coming.push(Coming { from: Arc::clone(from), names });
        let done = self.copy_names(from, at, covered);
        self.coming.pop();
        done
    }

    /// Copies what is still to come of the folder `from`, the innermost one,
    /// to `at`.
    fn copy_names(&mut self, from: &At<F>, at: &At<F>, covered: bool) -> Done<()> {
        let sayings = self.sayings;
        while let Some(name) = self.coming.last_mut().and_then(|coming| coming.names.pop()) {
            self.listen()?;
            self.say_in_time()?;
            // A step that was said covers nothing that comes after it.
            let covered = covered && self.sayings == sayings;
            // What went since the folder was read is nothing to copy.
            let Some(facts) = self.listed(from, &name)? else { continue };
            let drive = self.drive(at);
            let new = drive.names.instead(&name).unwrap_or_else(|| name.clone());
            self.copy(from, &name, facts, at, To { covered, ..To::new(new) })?;
        }
        Ok(())
    }

    fn copy_link(
        &mut self,
        from: &At<F>,
        name: &str,
        facts: &Facts,
        (into, gets): (&At<F>, Gets),
        mut to: To,
    ) -> Done<()> {
        let path = from.path_of(name);
        let target = self.tried(&path, None, |files| files.target(&from.folder, name))?;
        let Some(target) = target else { return Ok(()) };
        if !matches!(self.clear_way((from, name, facts), into, &mut to)?, Way::Clear) {
            return Ok(());
        }
        let make = |files: &F, folder: &F::Folder, new: &str| {
            let made = files.make_link(folder, new, &target);
            made.map_err(|e| if is_unsupported(&e) { because(Why::NoLinks) } else { e })
        };
        if self.take_name((from, name, facts), into, &mut to, &make)? != Taken::Yes {
            return Ok(());
        }
        let dress = self.rules().dress(facts, into, &gets, None);
        match self.files.dress_link(&into.folder, &to.name, &dress) {
            Ok(not_kept) => self.not_kept(not_kept),
            Err(_) => self.not_kept(vec![NotKept::Times]),
        }
        self.has_name((from, name, facts.seen), into, &to);
        Ok(())
    }

    fn copy_file(
        &mut self,
        from: &At<F>,
        name: &str,
        facts: Facts,
        (into, gets): (&At<F>, Gets),
        mut to: To,
    ) -> Done<()> {
        let path = from.path_of(name);
        let (source, drive) = (self.drive(from), self.drive(into));
        if drive.file_max.is_some_and(|max| facts.seen.size > max) {
            self.leave(&path, Some(&into.path_of(&to.name)), Why::TooLarge);
            return Ok(());
        }
        if !matches!(self.clear_way((from, name, &facts), into, &mut to)?, Way::Clear) {
            return Ok(());
        }
        if facts.links > 1 && self.add_name((from, name, &facts), into, &mut to)? {
            return Ok(());
        }
        if self.batch.dev != into.id.0 {
            self.flush()?;
            self.batch.dev = into.id.0;
            self.batch.fleeting = drive.is_fleeting();
        }
        let shares = drive.clones && drive.source == source.source;
        let saves = drive.remote;
        let part = self.part_name(into, &to.name);
        let (from, into) = (Arc::clone(from), Arc::clone(into));
        let name = name.to_owned();
        let (copied, checked) = (None, false);
        let part = Part { from, name, facts, into, to, gets, shares, saves, part, copied, checked };
        if facts.seen.size > SMALL && !shares {
            return self.copy_large(part);
        }
        self.batch.uncopied.0 += 1;
        self.batch.uncopied.1 += facts.seen.size;
        self.batch.ends.push_back(End::Name(Box::new(part)));
        let (files, bytes) = self.batch.uncopied;
        if files >= TOGETHER.0 || bytes >= TOGETHER.1 {
            self.copy_small()?;
        } else {
            return Ok(());
        }
        self.flush_when_full()
    }

    /// A name for a file that is not yet whole, which goes to `name`. On a
    /// drive that can go it is kept in mind: the drive may come back with
    /// it.
    fn part_name(&mut self, into: &At<F>, name: &str) -> String {
        let part = names::part(name, self.plan.mark, self.files.random());
        if self.batch.fleeting {
            self.parts.push((into.path.clone(), part.clone()));
        }
        part
    }

    /// Gives the copy of a file that was copied under another name that
    /// name too. False when the drive has no second names, or there is no
    /// such copy.
    fn add_name(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        into: &At<F>,
        to: &mut To,
    ) -> Done<bool> {
        if let Entry::Vacant(twin) = self.twins.entry(facts.id()) {
            // The copy is found by its name, so the next name waits for it.
            twin.insert(Twin { path: String::new(), seen: facts.seen });
            return Ok(false);
        }
        self.flush()?;
        // One that somebody wrote to since is copied as it is by now.
        let twin = self.twins.get(&facts.id());
        let twin = twin.filter(|twin| twin.seen.same_content(&facts.seen));
        let Some((folder, first)) = twin.and_then(|twin| split(&twin.path)) else {
            return Ok(false);
        };
        let (folder, first) = (&*folder.to_owned(), &*first.to_owned());
        let Ok(at) = self.place(folder) else { return Ok(false) };
        let unsupported = std::cell::Cell::new(false);
        let link = |files: &F, folder: &F::Folder, new: &str| {
            let linked = files.add_name(&at.folder, first, folder, new);
            // Too many names, or none but one: it is copied then.
            linked.or_else(|e| match e.raw_os_error() {
                Some(libc::EEXIST | libc::ENOSPC | libc::EDQUOT) => Err(e),
                _ => {
                    unsupported.set(true);
                    Ok(())
                }
            })
        };
        let taken = self.take_name((from, name, facts), into, to, &link)?;
        if unsupported.get() {
            self.not_kept(vec![NotKept::Names]);
            return Ok(false);
        }
        if taken == Taken::Yes {
            self.pace.bytes += facts.seen.size;
            self.has_name((from, name, facts.seen), into, to);
        }
        Ok(true)
    }

    // The way to a name.

    /// Looks what has the name `to` in `into`, and what that means for the
    /// file with `facts` on its way there.
    fn clear_way(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        into: &At<F>,
        to: &mut To,
    ) -> Done<Way> {
        // In a folder of the job's own nothing has a name yet; two that
        // are one to the drive, `a` and `A`, meet when the second is named.
        if into.fresh {
            return Ok(Way::Clear);
        }
        let path = from.path_of(name);
        loop {
            let goal = into.path_of(&to.name);
            let there =
                self.tried(&path, Some(&goal), |files| files.facts(&into.folder, &to.name))?;
            let there = match there {
                None => return Ok(Way::Shut),
                Some(None) => return Ok(Way::Clear),
                Some(Some(there)) => there,
            };
            if self.is_own(&goal, &path) {
                let same = facts.kind == there.kind && is_like(&facts.seen, &there.seen);
                if same && facts.kind == Kind::Folder {
                    return Ok(Way::Into);
                }
                if same && facts.kind == Kind::File
                    || self.holds_same((from, name, facts), (into, &to.name, &there))?
                {
                    self.has_name((from, name, facts.seen), into, to);
                    return Ok(Way::Shut);
                }
                // The drive took the copy back, and this is what was there
                // before, or somebody else's.
                self.given.remove(&self.hash(&goal));
            }
            if self.again
                && let Some(own) = self.next_own(into, &to.name, facts, &path)
            {
                (to.name, to.free, to.over) = (own, true, Over::Nothing);
                continue;
            }
            let itself = there.id() == facts.id() && from.id == into.id;
            if itself && !to.free {
                self.stays(&path, facts, to, None);
                return Ok(Way::Shut);
            }
            let folders = (facts.kind, there.kind) == (Kind::Folder, Kind::Folder);
            if !folders && self.is_ours(into, &to.name) {
                (to.free, to.over) = (true, Over::Nothing);
            }
            let is_known = self.plan.going_on || self.again;
            // If both are one folder, what has the name may be the file
            // itself, and is no reason for the old one to go.
            if is_known
                && !itself
                && to.over == Over::Nothing
                && self.holds_same((from, name, facts), (into, &to.name, &there))?
                && !(self.carrying && self.may_be_one(from, into))
            {
                self.stays(&path, facts, to, Some(into));
                return Ok(Way::Shut);
            }
            if is_known
                && self.plan.going_on
                && to.over == Over::Nothing
                && let Some(twin) = self.numbered_twin((from, name, facts), into, &to.name)?
                && !(self.carrying && self.may_be_one(from, into))
            {
                to.name = twin;
                self.stays(&path, facts, to, Some(into));
                return Ok(Way::Shut);
            }
            if to.free {
                to.name = names::next(&to.name, facts.kind == Kind::Folder);
                continue;
            }
            // Of what an undo was stopped in some is back already.
            if folders && (to.alone || !self.undoing() || self.plan.going_on) {
                return Ok(Way::Into);
            }
            if to.over != Over::Nothing {
                return Ok(Way::Clear);
            }
            self.clash((from, name, facts), (into, to, &there));
            return Ok(Way::Shut);
        }
    }

    /// The name after `name` in `into` of a file that holds the same: an
    /// earlier run gave it that one.
    fn numbered_twin(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        into: &At<F>,
        taken: &str,
    ) -> Done<Option<String>> {
        if facts.kind != Kind::File {
            return Ok(None);
        }
        let mut twin = taken.to_owned();
        loop {
            twin = names::next(&twin, false);
            let Ok(Some(there)) = self.files.facts(&into.folder, &twin) else { return Ok(None) };
            if self.holds_same((from, name, facts), (into, &twin, &there))? {
                return Ok(Some(twin));
            }
        }
    }

    /// The name after `name` in `into` that this job gave the file at `path`
    /// before a drive went, since something else had that name.
    fn next_own(&mut self, into: &At<F>, name: &str, facts: &Facts, path: &str) -> Option<String> {
        let mut name = name.to_owned();
        loop {
            name = names::next(&name, facts.kind == Kind::Folder);
            if self.is_own(&into.path_of(&name), path) {
                return Some(name);
            }
            let is_taken = matches!(self.files.facts(&into.folder, &name), Ok(Some(_)));
            if !is_taken && !self.is_ours(into, &name) {
                return None;
            }
        }
    }

    /// Whether what has the name in `into` was put there by this job, of
    /// another item: two of them never replace each other, as `A` and `a`
    /// would on a drive to which they are one name. The second gets the next
    /// free one.
    pub(super) fn is_ours(&mut self, into: &At<F>, name: &str) -> bool {
        let known = self.known_name(into, name);
        let path = self.hash(&into.path_of(&known));
        !self.undoing() && (self.given.contains_key(&path) || self.joined.contains(&path))
    }

    /// Takes that a file is where it goes to already. With `found`, that is
    /// another file with the same in it, in this folder, so that a move takes
    /// the old one away.
    fn stays(&mut self, path: &str, facts: &Facts, to: &To, found: Option<&At<F>>) {
        self.open.stayed += 1;
        self.pace.done += 1;
        self.pace.bytes += if facts.kind == Kind::File { facts.seen.size } else { 0 };
        let Some(into) = found else { return };
        self.came(path, facts.seen.size, into);
        if self.carrying {
            self.goals.entry(into.id.0).or_insert_with(|| Arc::clone(into));
            self.note_carried(path, facts.seen, &to.name, How::There, false);
        }
    }

    /// Has `make` give the file at `from` the name `to` in `into`, after
    /// what has it went to the Trash if the person chose that. The name may
    /// change on the way, to the next free one.
    pub(super) fn take_name(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        into: &At<F>,
        to: &mut To,
        make: &Give<'_, F>,
    ) -> Done<Taken> {
        let path = from.path_of(name);
        loop {
            let goal = into.path_of(&to.name);
            if to.over != Over::Nothing && self.is_ours(into, &to.name) {
                (to.free, to.over) = (true, Over::Nothing);
            }
            let put_away = match to.over {
                Over::Nothing => None,
                over => match self.put_away(into, &to.name, over)? {
                    Ok(put_away) => put_away,
                    Err(InTheWay::Stays(why)) => {
                        self.leave(&path, Some(&goal), why);
                        return Ok(Taken::No);
                    }
                    Err(InTheWay::Another(there)) => {
                        to.over = Over::Nothing;
                        self.clash((from, name, facts), (into, to, &there));
                        return Ok(Taken::No);
                    }
                },
            };
            self.will_change(into);
            let Err(e) = make(self.files, &into.folder, &to.name) else { return Ok(Taken::Yes) };
            if let Some(put_away) = put_away {
                self.put_back_again(into, &to.name, put_away);
            }
            match e.raw_os_error() {
                Some(libc::EXDEV) => return Ok(Taken::Apart),
                Some(libc::EEXIST) if to.free || into.fresh || self.is_ours(into, &to.name) => {
                    to.name = names::next(&to.name, facts.kind == Kind::Folder);
                }
                Some(libc::EEXIST) => {
                    // Somebody else was quicker. If it is gone again, so is
                    // what was in the way.
                    match self.files.facts(&into.folder, &to.name) {
                        Ok(Some(there)) => {
                            to.over = Over::Nothing;
                            self.clash((from, name, facts), (into, to, &there));
                            return Ok(Taken::No);
                        }
                        Ok(None) => {}
                        Err(e) => {
                            if self.failed(&path, Some(&goal), &e)? == Next::LeftOut {
                                return Ok(Taken::No);
                            }
                        }
                    }
                }
                _ => {
                    if self.failed(&path, Some(&goal), &e)? == Next::LeftOut {
                        return Ok(Taken::No);
                    }
                }
            }
        }
    }

    /// Takes that the copy of the file `name` has its name and is whole.
    fn has_name(&mut self, (from, name, seen): (&At<F>, &str, Seen), into: &At<F>, to: &To) {
        let (old, path) = (from.path_of(name), into.path_of(&to.name));
        self.came(&old, seen.size, into);
        let new = self.hash(&path);
        let first = self.given.insert(new, self.hash(&old)).is_none() | self.unnoted.remove(&new);
        if let Some(twin) = self.twins.get_mut(&(seen.dev, seen.ino))
            && twin.path.is_empty()
        {
            *twin = Twin { path: path.clone(), seen };
        }
        if self.carrying {
            self.waiting_bytes += seen.size;
            self.goals.entry(into.id.0).or_insert_with(|| Arc::clone(into));
            let has_others = self.known_gets(from, into).handed.is_some() || into.closes();
            self.note_carried(&old, seen, &to.name, How::Made, has_others);
        } else if first && !to.covered {
            match self.seen_at(&path) {
                Some(seen) => self.note(Step::Made { path, seen }),
                // The drive went right behind it.
                None => _ = self.unnoted.insert(new),
            }
        }
        self.count();
    }

    /// Whether both hold the same: files the same bytes, links the same
    /// target. A folder is the same as none.
    pub(super) fn holds_same(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        (into, new, there): (&At<F>, &str, &Facts),
    ) -> Done<bool> {
        match (facts.kind, there.kind) {
            (Kind::Link, Kind::Link) => {
                let one = self.files.target(&from.folder, name);
                let other = self.files.target(&into.folder, new);
                Ok(matches!((one, other), (Ok(one), Ok(other)) if one == other))
            }
            (Kind::File, Kind::File) if facts.seen.size == there.seen.size => {
                let files = self.files;
                let (Ok(one), Ok(other)) =
                    (files.open(&from.folder, name), files.open(&into.folder, new))
                else {
                    return Ok(false);
                };
                // What cannot be read is not known to be the same.
                match same_bytes(files, &one, &other, &mut || self.listen()) {
                    Err(Fault::Halt(halt)) => Err(halt),
                    same => Ok(same.unwrap_or(false)),
                }
            }
            _ => Ok(false),
        }
    }

    // The batch.

    /// Copies the files at the end of the batch that are not copied yet,
    /// several at once.
    fn copy_small(&mut self) -> Done<()> {
        if self.batch.uncopied.0 == 0 {
            return Ok(());
        }
        self.listen()?;
        let mut ends = std::mem::take(&mut self.batch.ends);
        self.batch.uncopied = (0, 0);
        let parts: Vec<&Part<F>> = ends
            .iter()
            .filter_map(|end| match end {
                End::Name(part) if part.copied.is_none() => Some(&**part),
                _ => None,
            })
            .collect();
        let spins = parts.first().is_some_and(|part| {
            let known =
                |at: &At<F>| self.drives.get(&at.id.0).is_some_and(|(_, drive)| drive.spins);
            known(&part.from) || known(&part.into)
        });
        // One head goes to one place at a time.
        let threads = if spins { 1 } else { self.crew.next() };
        let (began, worked) = (Instant::now(), self.files.worked());
        let outcomes = copy_together(self, &parts, threads);
        if threads == 1 {
            self.crew.saw(began.elapsed(), self.files.worked().saturating_sub(worked));
        }
        let mut outcomes = outcomes.into_iter();
        let mut halted = None;
        let mut left = VecDeque::with_capacity(ends.len());
        while let Some(end) = ends.pop_front() {
            let End::Name(mut part) = end else {
                left.push_back(end);
                continue;
            };
            if part.copied.is_none() {
                let outcome = outcomes.next().unwrap_or(Err(Fault::Changed));
                let copied = match outcome {
                    Ok(copied) => Ok(Some(copied)),
                    // The others are whole, so they stay for the end.
                    Err(_) if halted.is_some() => Ok(None),
                    Err(fault) => self.copy_again(&mut part, fault),
                };
                match copied {
                    Ok(Some(copied)) => part.copied = Some(copied),
                    Ok(None) => continue,
                    Err(halt) => {
                        halted = Some(halt);
                        continue;
                    }
                }
                self.wrote(part.facts.seen.size);
            }
            left.push_back(End::Name(part));
        }
        self.batch.ends = left;
        halted.map_or(Ok(()), Err)
    }

    /// Copies a file by itself, a piece at a time, and puts it in the batch.
    fn copy_large(&mut self, mut part: Part<F>) -> Done<()> {
        self.copy_small()?;
        self.listen()?;
        let copied = match self.copy_one(&part)? {
            Ok(copied) => Some(copied),
            Err(fault) => self.copy_again(&mut part, fault)?,
        };
        let Some(copied) = copied else { return Ok(()) };
        part.copied = Some(copied);
        self.batch.ends.push_back(End::Name(Box::new(part)));
        self.flush_when_full()
    }

    /// Copies a file again whose first try ended with `fault`, as long as it
    /// is worth it; none when it is left out.
    fn copy_again(&mut self, part: &mut Part<F>, mut fault: Fault) -> Done<Option<Copied>> {
        let (path, goal) = (part.from.path_of(&part.name), part.into.path_of(&part.to.name));
        let mut changed = 0;
        loop {
            match fault {
                Fault::Halt(halt) => return Err(halt),
                Fault::Io(e) if e.raw_os_error() == Some(libc::EEXIST) => {
                    part.part = self.part_name(&part.into, &part.to.name);
                }
                Fault::Io(e) => {
                    if self.failed(&path, Some(&goal), &e)? == Next::LeftOut {
                        return Ok(None);
                    }
                }
                Fault::Changed => {
                    changed += 1;
                    if changed == 2 {
                        self.leave(&path, Some(&goal), Why::Changed);
                        return Ok(None);
                    }
                }
            }
            match self.copy_one(part)? {
                Ok(copied) => return Ok(Some(copied)),
                Err(again) => fault = again,
            }
        }
    }

    /// Copies a file's content while it hears what the person says. The
    /// bytes of a try that failed do not count.
    fn copy_one(&mut self, part: &Part<F>) -> Done<Result<Copied, Fault>> {
        let (bytes, written) = (self.pace.bytes, self.batch.written);
        let rules = self.rules();
        let files = self.files;
        let mut at = 0;
        let copied = copy_part(files, part, &rules, &mut Vec::new(), &mut |piece| {
            at += piece;
            self.wrote(piece);
            if self.batch.fleeting && self.batch.written >= HOLDS.1 {
                self.write_out(&part.into, Some((part, at)))?;
                self.written_out();
            }
            self.listen().map_err(Fault::Halt)
        });
        if copied.is_err() {
            (self.pace.bytes, self.batch.written) = (bytes, written);
        }
        match copied {
            Err(Fault::Halt(halt)) => Err(halt),
            copied => Ok(copied),
        }
    }

    /// Has the drive of `into` written out. Meanwhile the system reads what
    /// is copied next, the rest of the file of `now` first, so that the drive
    /// does not stand still until that is read.
    fn write_out(&self, into: &At<F>, now: Option<(&Part<F>, u64)>) -> io::Result<()> {
        let source = |dev| self.drives.get(&dev).map(|(_, drive)| &drive.source);
        let apart = |from: &At<F>| source(from.id.0) != source(into.id.0);
        let now = now.filter(|(part, _)| apart(&part.from)).map(|(part, at)| Ahead {
            folder: &part.from.folder,
            name: &part.name,
            at,
        });
        let folders = self.coming.iter().rev().filter(|coming| apart(&coming.from));
        let inside = folders.flat_map(|Coming { from, names }| {
            names.iter().rev().map(|name| Ahead { folder: &from.folder, name, at: 0 })
        });
        let items = self.items.get(self.next..).unwrap_or_default().iter();
        let items = items.map_while(|item| {
            let (folder, name) = split(&item.path)?;
            let from = self.places.iter().find(|at| at.path == folder && apart(at))?;
            Some(Ahead { folder: &from.folder, name, at: 0 })
        });
        let next: Vec<_> = now.into_iter().chain(inside).chain(items).take(HOLDS.0).collect();
        if next.is_empty() {
            return self.files.write_out(&into.folder);
        }
        let written = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| self.files.read_ahead(&next, HOLDS.1, &written));
            let done = self.files.write_out(&into.folder);
            written.store(true, Ordering::Relaxed);
            done
        })
    }

    fn rules(&self) -> CopyRules {
        CopyRules { as_root: self.as_root(), as_of: self.plan.as_of, umask: self.umask }
    }

    /// Takes that `bytes` more were written. On a drive that can be taken
    /// out they count once they are written out.
    fn wrote(&mut self, bytes: u64) {
        self.batch.written += bytes;
        if !self.batch.fleeting {
            self.written_out();
        }
    }

    fn written_out(&mut self) {
        self.pace.bytes += std::mem::take(&mut self.batch.written);
        self.went_on();
    }

    fn flush_when_full(&mut self) -> Done<()> {
        let holds = if self.batch.fleeting { HOLDS } else { (0, 0) };
        if self.batch.ends.len() >= holds.0 || self.batch.written >= holds.1 {
            return self.flush();
        }
        Ok(())
    }

    /// Finishes everything in the batch: copies what is not copied, has it
    /// written out where the drive could go, and gives each file its name.
    pub(super) fn flush(&mut self) -> Done<()> {
        self.copy_small()?;
        while self.batch.fleeting && !self.write_out_parts()? {
            self.copy_small()?;
        }
        if self.check {
            self.check_parts()?;
        }
        self.batch.folders = 0;
        while let Some(end) = self.batch.ends.pop_front() {
            match end {
                End::Name(part) => self.name_part(part)?,
                End::Dress(made) => self.dress_folder(&made)?,
            }
        }
        Ok(())
    }

    /// Has the copies written out. False when that failed for want of room
    /// and they are to be copied again.
    fn write_out_parts(&mut self) -> Done<bool> {
        let into = self.batch.ends.iter().find_map(|end| match end {
            End::Name(part) => Some(Arc::clone(&part.into)),
            End::Dress(_) => None,
        });
        let Some(into) = into else { return Ok(true) };
        let Err(e) = self.write_out(&into, None) else {
            self.written_out();
            return Ok(true);
        };
        // The drive does not say which of them it did not take, so none of
        // them counts as whole.
        self.batch.written = 0;
        for end in &mut self.batch.ends {
            if let End::Name(part) = end {
                remove_part(self.files, part);
                self.batch.uncopied.0 += 1;
                self.batch.uncopied.1 += part.facts.seen.size;
            }
        }
        if self.failed(&into.path, None, &e)? == Next::Retry {
            return Ok(false);
        }
        self.batch.uncopied = (0, 0);
        // The folder's row says nothing of the files: each has one.
        self.open.left.pop();
        let ends = std::mem::take(&mut self.batch.ends);
        for end in ends {
            match end {
                End::Name(part) => {
                    let goal = part.into.path_of(&part.to.name);
                    self.leave(&part.from.path_of(&part.name), Some(&goal), Why::Unreadable);
                }
                End::Dress(made) => self.batch.ends.push_back(End::Dress(made)),
            }
        }
        Ok(true)
    }

    /// Reads each copy back from the drive and leaves out those that are
    /// not what was read.
    fn check_parts(&mut self) -> Done<()> {
        let mut ends = std::mem::take(&mut self.batch.ends);
        let mut halted = None;
        for end in ends.make_contiguous() {
            let End::Name(part) = end else { continue };
            if halted.is_some() {
                break;
            }
            if part.copied.is_none() {
                continue;
            }
            let files = self.files;
            let same = (|| {
                let copy = files.open(&part.into.folder, &part.part)?;
                files.forget(&copy)?;
                let old = files.open(&part.from.folder, &part.name)?;
                same_bytes(files, &old, &copy, &mut || self.listen())
            })();
            let why = match same {
                Ok(true) => {
                    part.checked = true;
                    continue;
                }
                Ok(false) => Why::Differs,
                Err(Fault::Io(e)) => crate::why::why(&e),
                Err(Fault::Changed) => Why::Changed,
                Err(Fault::Halt(halt)) => {
                    halted = Some(halt);
                    continue;
                }
            };
            remove_part(files, part);
            let goal = part.into.path_of(&part.to.name);
            self.leave(&part.from.path_of(&part.name), Some(&goal), why);
        }
        ends.retain(|end| !matches!(end, End::Name(part) if part.copied.is_none()));
        self.batch.ends = ends;
        halted.map_or(Ok(()), Err)
    }

    /// Gives a copy that is whole its name.
    fn name_part(&mut self, mut part: Box<Part<F>>) -> Done<()> {
        let Some(copied) = part.copied.take() else { return Ok(()) };
        let (from, into) = (Arc::clone(&part.from), Arc::clone(&part.into));
        let rename = |files: &F, folder: &F::Folder, new: &str| {
            files.rename(folder, &part.part, folder, new)
        };
        let mut to = part.to.clone();
        let taken = self.take_name((&from, &part.name, &part.facts), &into, &mut to, &rename);
        if taken == Ok(Taken::Yes) {
            let checked = &mut self.open.checked;
            *if part.checked { &mut checked.0 } else { &mut checked.1 } += 1;
            self.has_name((&from, &part.name, copied.seen), &into, &to);
            if copied.not_kept.contains(&NotKept::Rights) {
                self.note_other_rights(&from.path_of(&part.name));
            }
            self.not_kept(copied.not_kept);
            return Ok(());
        }
        // Left out, or for the person to say: then it is copied again.
        let _ = self.files.remove(&into.folder, &part.part);
        self.pace.bytes = self.pace.bytes.saturating_sub(part.facts.seen.size);
        taken.map(|_| ())
    }

    fn dress_folder(&mut self, made: &Made<F>) -> Done<()> {
        let path = &made.at.path;
        let dressed = self.tried(path, None, |files| {
            let from = Held::Folder(&made.from.folder);
            files.dress(Some(from), Held::Folder(&made.at.folder), &made.dress)
        })?;
        if dressed.as_ref().is_none_or(|not_kept| not_kept.contains(&NotKept::Rights)) {
            self.note_other_rights(&made.from.path);
        }
        self.not_kept(dressed.unwrap_or_default());
        Ok(())
    }

    /// Takes away what is not whole, before the job begins anew.
    pub(super) fn drop_batch(&mut self) {
        for end in std::mem::take(&mut self.batch).ends {
            if let End::Name(mut part) = end {
                remove_part(self.files, &mut part);
            }
        }
    }

    /// Takes away what is not whole, when the job ends in the middle; the
    /// folders it made are finished as they are.
    pub(super) fn drop_parts(&mut self) {
        for mut end in std::mem::take(&mut self.batch.ends) {
            match &mut end {
                End::Name(part) => remove_part(self.files, part),
                End::Dress(made) => {
                    let from = Some(Held::Folder(&made.from.folder));
                    let to = Held::Folder(&made.at.folder);
                    // A drive that is gone takes no more of it.
                    let _ = self.files.dress(from, to, &made.dress);
                }
            }
        }
    }
}

fn remove_part<F: Files>(files: &F, part: &mut Part<F>) {
    if part.copied.take().is_some() {
        // What cannot be taken away now is found by the record of the job.
        let _ = files.remove(&part.into.folder, &part.part);
    }
}

/// Whether what a job gave a name is there as it left it: a folder whatever
/// is in it, a file with the size of the old one and its time, which FAT
/// keeps to two seconds.
pub(super) fn is_like(seen: &Seen, there: &Seen) -> bool {
    let is_near = seen.modified.0.abs_diff(there.modified.0) <= 2;
    seen.folder == there.folder && (seen.folder || seen.size == there.size && is_near)
}

/// What a copy goes by.
struct CopyRules {
    as_root: bool,
    as_of: Option<Moment>,
    umask: u32,
}

impl CopyRules {
    /// How a copy in `into` of what `facts` are of is to be. One that root
    /// makes belongs to whoever has the folder, however deep it is, and
    /// nobody else may write to it: the old file's rights were for the
    /// place it was in, and a program may have set them before the
    /// administrator said yes. What a shared folder hands down stands, though.
    ///
    /// One that takes the `place` of an earlier or later version of itself
    /// has the rights of that: what the person made private since is not to
    /// be open again.
    fn dress<F: Files>(
        &self,
        facts: &Facts,
        into: &Place<F>,
        gets: &Gets,
        place: Option<&Facts>,
    ) -> Dress {
        if let Some(there) = place {
            return Dress {
                mode: there.mode & 0o777,
                owner: self.as_root.then_some(there.owner),
                lists: ListsFrom::Folder,
                accessed: facts.accessed,
                modified: facts.seen.modified,
            };
        }
        let mode = if gets.as_new {
            as_new(facts.kind) & !self.umask
        } else if self.as_root {
            facts.mode & 0o755
        } else if facts.kind == Kind::Folder {
            facts.mode & 0o2777
        } else {
            facts.mode & 0o777
        };
        let (mode, lists) = match &gets.handed {
            Some(handed) => (handed.mode(mode), ListsFrom::Folder),
            None if self.as_root || gets.as_new => (mode, ListsFrom::Folder),
            None if gets.instead => (mode, ListsFrom::SourceAlone),
            None => (mode, ListsFrom::Source),
        };
        let mode = if into.closes() { mode & !7 } else { mode };
        Dress {
            mode,
            owner: self.as_root.then_some(into.owner),
            lists,
            accessed: facts.accessed,
            modified: facts.seen.modified,
        }
    }
}

/// Copies `parts` with this many threads at once, and gives what came of
/// each.
fn copy_together<F: Files, T: Talk>(
    job: &Job<'_, F, T>,
    parts: &[&Part<F>],
    threads: usize,
) -> Vec<Result<Copied, Fault>> {
    let (files, rules) = (job.files, job.rules());
    let copy = |part: &Part<F>, buffer: &mut Vec<u8>| {
        copy_part(files, part, &rules, buffer, &mut |_| Ok(()))
    };
    if threads == 1 || parts.len() == 1 {
        let mut buffer = Vec::new();
        return parts.iter().map(|part| copy(part, &mut buffer)).collect();
    }
    let next = AtomicUsize::new(0);
    let work = || {
        let (mut done, mut buffer) = (Vec::new(), Vec::new());
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(part) = parts.get(at) else { return done };
            done.push((at, copy(part, &mut buffer)));
        }
    };
    let mut done: Vec<_> = std::thread::scope(|scope| {
        let threads = threads.min(parts.len());
        let others: Vec<_> = (1..threads).map(|_| scope.spawn(work)).collect();
        let mut done = work();
        for other in others {
            match other.join() {
                Ok(more) => done.extend(more),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        done
    });
    done.sort_unstable_by_key(|&(at, _)| at);
    done.into_iter().map(|(_, outcome)| outcome).collect()
}

/// Copies one file to a name of its own beside its place, as the old one is,
/// and leaves nothing there if that fails. The content goes through
/// `buffer`, and `between` is told after each piece how large it was.
fn copy_part<F: Files>(
    files: &F,
    part: &Part<F>,
    rules: &CopyRules,
    buffer: &mut Vec<u8>,
    between: &mut dyn FnMut(u64) -> Result<(), Fault>,
) -> Result<Copied, Fault> {
    let from = files.open(&part.from.folder, &part.name)?;
    let facts = files.facts_of(Held::File(&from))?;
    // What was trusted is still the same when it is opened.
    let late =
        rules.as_of.is_some_and(|yes| facts.seen.changed > yes) && facts.seen != part.facts.seen;
    if facts.kind != Kind::File || facts.id() != part.facts.id() || late {
        return Err(Fault::Changed);
    }
    let into = &part.into.folder;
    let to = files.create(into, &part.part, 0o600)?;
    let copied = (|| {
        if part.shares {
            match files.share_data(&from, &to) {
                Ok(()) => {}
                Err(e) if is_unsupported(&e) => {
                    copy_bytes(files, (&from, &to), &facts, buffer, between)?;
                }
                Err(e) => return Err(e.into()),
            }
        } else {
            copy_bytes(files, (&from, &to), &facts, buffer, between)?;
        }
        if files.facts_of(Held::File(&from))?.seen != facts.seen {
            return Err(Fault::Changed);
        }
        let present = part.present(files)?;
        let there = present.as_ref().map(|(there, _)| there);
        let dress = rules.dress(&facts, &part.into, &part.gets, there);
        let mut not_kept = files.dress(Some(Held::File(&from)), Held::File(&to), &dress)?;
        // A shared folder gave the new file lists that the one there may
        // not have.
        let differ = |lists: &Lists| *lists != Lists::default() || part.gets.handed.is_some();
        if let Some((_, lists)) = present.filter(|(_, lists)| differ(lists)) {
            let id = files.facts_of(Held::File(&to))?.id();
            let rights = NewRights { mode: dress.mode, lists, ..NewRights::default() };
            if files.set_rights(into, &part.part, id, &rights).is_err() {
                not_kept.push(NotKept::Rights);
            }
        }
        if part.saves {
            files.save(&to)?;
        }
        Ok(not_kept)
    })();
    drop(to);
    match copied {
        Ok(not_kept) => Ok(Copied { seen: facts.seen, not_kept }),
        Err(fault) => {
            let _ = files.remove(into, &part.part);
            Err(fault)
        }
    }
}

fn copy_bytes<F: Files>(
    files: &F,
    (from, to): (&F::File, &F::File),
    facts: &Facts,
    buffer: &mut Vec<u8>,
    between: &mut dyn FnMut(u64) -> Result<(), Fault>,
) -> Result<(), Fault> {
    let size = facts.seen.size;
    let has_holes = facts.held < size;
    let piece = usize::try_from(size).unwrap_or(PIECE).clamp(1, PIECE);
    if buffer.len() < piece {
        buffer.resize(piece, 0);
    }
    let mut at = 0;
    // One that grew meanwhile is found out by its size after. A few of the
    // system's own say no size and still have content.
    while at < size || size == 0 {
        let read = files.read(from, at, &mut buffer[..piece])?;
        if read == 0 {
            break;
        }
        if has_holes {
            for (grain, bytes) in buffer[..read].chunks(GRAIN).enumerate() {
                if bytes.iter().any(|&byte| byte != 0) {
                    files.write(to, at + (grain * GRAIN) as u64, bytes)?;
                }
            }
        } else {
            files.write(to, at, &buffer[..read])?;
        }
        at += read as u64;
        between(read as u64)?;
    }
    // Another computer can say a size that the file does not have any more.
    if size > 0 && at != size {
        return Err(Fault::Changed);
    }
    if has_holes {
        files.set_size(to, at)?;
    }
    Ok(())
}

/// Whether two files hold the same bytes.
fn same_bytes<F: Files>(
    files: &F,
    one: &F::File,
    other: &F::File,
    between: &mut dyn FnMut() -> Done<()>,
) -> Result<bool, Fault> {
    let (mut first, mut second) = (vec![0; PIECE], vec![0; PIECE]);
    let mut at = 0;
    loop {
        between().map_err(Fault::Halt)?;
        let read = files.read(one, at, &mut first)?;
        // The other may give fewer bytes at once.
        let mut got = 0;
        while got < read.max(1) {
            let more = files.read(other, at + got as u64, &mut second[got..read.max(1)])?;
            if more == 0 {
                break;
            }
            got += more;
        }
        if got != read || first[..read] != second[..read] {
            return Ok(false);
        }
        if read == 0 {
            return Ok(true);
        }
        at += read as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_threads_copy_what_one_would_wait_for() {
        const TOOK: Duration = Duration::from_millis(8);
        let mut crew = Crew::default();
        // Nothing is known of the drive yet.
        assert_eq!(crew.next(), 1);
        crew.saw(TOOK, TOOK * 7 / 8);
        assert_eq!(crew.next(), 1);
        crew.saw(TOOK, TOOK / 2);
        let next: Vec<_> = (0..LOOK_EVERY).map(|_| crew.next()).collect();
        let (last, others) = next.split_last().unwrap();
        assert!(others.iter().all(|&threads| threads == AT_ONCE));
        // From time to time one shows whether they still are to wait.
        assert_eq!(*last, 1);
        crew.saw(TOOK, TOOK);
        assert_eq!(crew.next(), 1);
    }
}
