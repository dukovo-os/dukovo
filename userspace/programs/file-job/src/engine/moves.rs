// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Moves. Within a filesystem a file only gets another name. Between two it
//! is copied, all of it is written out, and only then does the old one go,
//! if nobody changed it since: `tla/FileMove.tla` is the model of that.

use std::collections::HashMap;
use std::sync::Arc;

use file_work::plan::{Item, Seen, Step};
use file_work::said::Why;
use file_work::{is_in, places, split};

use super::clashes::Over;
use super::copy::{Taken, To};
use super::handed::rights_step;
use super::{At, Done, Halt, Job, Next, Place};
use crate::files::{Facts, Files, Kind, Lists};
use crate::talk::Talk;
use crate::why::why;

/// How many items' old files wait to go, or bytes of them, before the drive
/// is written out for all of them.
const WAITING: (usize, u64) = if cfg!(test) { (3, 64) } else { (1000, 64 << 20) };

/// How often a file that was just made is looked at before a job goes on
/// without having seen it.
pub(super) const LOOKS: usize = 3;

/// How a copy came to be where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum How {
    /// The job made it.
    Made,
    /// The same was there before, or a folder of the name.
    There,
}

/// What became of an old file whose copy is there, or of a folder with all in
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Went {
    /// It went, and the copy has all of its names and nothing else.
    Whole,
    /// It went, and in the copy some names are others, or were there.
    Renamed,
    /// It is there, or some of it.
    Not,
}

/// What a move between drives noted of a file it copied.
pub(super) struct Carried {
    /// The old file as it was copied.
    seen: Seen,
    /// The name of the new one, in the copy of the folder that the old one
    /// is in.
    pub(super) name: Box<str>,
    how: How,
    /// Whether the new one has rights of its own: its folder handed them
    /// down, or those of the old one could not be given to it.
    has_others: bool,
}

/// An item whose copy is there, but whose old file did not go yet.
pub(super) struct Away {
    /// Its old path.
    from: String,
    /// The folder of the new one.
    into: String,
}

impl<F: Files, T: Talk> Job<'_, F, T> {
    pub(super) fn move_item(&mut self, item: &Item) -> Done<()> {
        let Some((from, name, facts)) = self.source(item)? else { return Ok(()) };
        let Some((into, to)) = self.target(item)? else { return Ok(()) };
        if self.is_into(&facts, &into) {
            self.leave(&item.path, item.to.as_deref(), Why::IntoItself);
            return Ok(());
        }
        self.move_to(&from, &name, facts, &into, to)
    }

    /// Moves `name` in `from`, with all in it, to `into`.
    pub(super) fn move_to(
        &mut self,
        from: &At<F>,
        name: &str,
        facts: Facts,
        into: &At<F>,
        mut to: To,
    ) -> Done<()> {
        let path = from.path_of(name);
        self.pace.at(&path);
        if !self.is_trusted(&facts) {
            self.leave(&path, Some(&into.path_of(&to.name)), Why::Changed);
            return Ok(());
        }
        if from.id == into.id && name == to.name && !to.free {
            self.open.stayed += 1;
            self.count();
            return Ok(());
        }
        if from.id.0 != into.id.0 || self.as_root() && is_opened(from, into) {
            return self.carry(from, name, facts, into, to);
        }
        if facts.kind == Kind::Folder && !to.free && to.over == Over::Nothing && !self.undoing() {
            let there = self.tried(&path, Some(&into.path_of(&to.name)), |files| {
                files.facts(&into.folder, &to.name)
            })?;
            match there {
                None => return Ok(()),
                // Not when only the capitals of its own name change, on a
                // drive to which that is one name.
                Some(Some(there)) if there.kind == Kind::Folder && there.id() != facts.id() => {
                    return self.merge(from, name, &facts, into, &to.name);
                }
                Some(_) => {}
            }
        }
        let rename = |files: &F, folder: &F::Folder, new: &str| {
            files.rename(&from.folder, name, folder, new)
        };
        let Some(old) = self.hand_down((from, name, &facts), (into, &to))? else {
            return Ok(());
        };
        self.will_change(from);
        let taken = self.take_name((from, name, &facts), into, &mut to, &rename);
        if taken != Ok(Taken::Yes) {
            self.take_rights_back(&old);
        }
        match taken? {
            Taken::Yes => {
                self.moved(path, facts.seen, into, &to.name);
                self.count();
                Ok(())
            }
            Taken::No => Ok(()),
            Taken::Apart => self.carry(from, name, facts, into, to),
        }
    }

    /// Notes that what was at `from` is `name` in `into` now.
    fn moved(&mut self, from: String, seen: Seen, into: &At<F>, name: &str) {
        let to = into.path_of(name);
        let seen = if self.known_drive(into).keeps_numbers() {
            seen
        } else {
            self.seen_at(&to).unwrap_or(seen)
        };
        self.came(&from, seen.size, into);
        self.gone.insert(self.hash(&from));
        self.given.insert(self.hash(&to), self.hash(&from));
        self.touched.insert((seen.dev, seen.ino));
        if self.putting_back {
            self.out_of_trash(&from);
            self.note(Step::Back { at: from, path: to, seen });
        } else {
            self.note(Step::Moved { from, to, seen });
        }
    }

    /// Moves what is in a folder into another one of its name, and takes the
    /// old one away if nothing is left in it.
    fn merge(
        &mut self,
        from: &At<F>,
        name: &str,
        facts: &Facts,
        into: &At<F>,
        new: &str,
    ) -> Done<()> {
        let path = from.path_of(name);
        let Some((source, _)) = self.enter(from, name, Some(facts.id()))? else { return Ok(()) };
        let new = self.known_name(into, new);
        let Some((target, _)) = self.enter(into, &new, None)? else { return Ok(()) };
        if let Some(keeper) = self.closed(&target.path) {
            self.leave(&path, Some(&target.path), Why::Kept(keeper));
            return Ok(());
        }
        let (source, target) = (Arc::new(source), Arc::new(target));
        let names = self.tried(&path, None, |files| files.names(&source.folder))?;
        for name in names.unwrap_or_default() {
            self.listen()?;
            let path = source.path_of(&name);
            let facts = self.tried(&path, None, |files| files.facts(&source.folder, &name))?;
            let Some(Some(facts)) = facts else { continue };
            self.move_to(&source, &name, facts, &target, To::new(name.as_str()))?;
        }
        self.count();
        if !self.take_folder(from, name, facts) {
            self.hollow.push(path);
        }
        Ok(())
    }

    /// Takes away the folder `name` if it is empty.
    fn take_folder(&mut self, from: &At<F>, name: &str, facts: &Facts) -> bool {
        let Ok(rights) = from.rights_to_note(self.files, name, facts) else { return false };
        self.will_change(from);
        if self.files.remove_folder(&from.folder, name).is_err() {
            return false;
        }
        let path = from.path_of(name);
        self.gone.insert(self.hash(&path));
        if self.putting_back {
            self.out_of_trash(&path);
            return true;
        }
        rights.into_iter().for_each(|step| self.note(step));
        self.note(Step::Gone { path, folder: true, mode: facts.mode });
        true
    }

    /// Takes away the folders that a name in them kept, now that all of
    /// those are answered: the innermost first, as they were met.
    pub(super) fn empty_hollow(&mut self) -> Done<()> {
        for path in std::mem::take(&mut self.hollow) {
            let Some((folder, name)) = split(&path) else { continue };
            let Ok(at) = self.place(folder) else { continue };
            let Ok(Some(facts)) = self.files.facts(&at.folder, name) else { continue };
            self.take_folder(&at, name, &facts);
        }
        Ok(())
    }

    /// Has what was called `spare` only while others changed their names have
    /// its old name `path` again if it did not get the one it was to have, or
    /// the next free name after that.
    pub(super) fn leave_spare(&mut self, spare: &str, path: &str) -> Done<()> {
        let Some(facts) = self.facts_at(spare) else { return Ok(()) };
        let (Some((folder, name)), Some((_, new))) = (split(spare), split(path)) else {
            return Ok(());
        };
        let Some(at) = self.opened(folder, spare, Some(path))? else { return Ok(()) };
        if self.facts_at(path).is_some() {
            self.leave(path, None, Why::Taken);
        }
        let done = self.pace.done;
        self.move_to(&at, name, facts, &at, To { free: true, ..To::new(new) })?;
        self.pace.done = done;
        Ok(())
    }

    // Between two filesystems.

    /// Copies an item to another filesystem, and has the old one go when all
    /// of it is written out.
    fn carry(&mut self, from: &At<F>, name: &str, facts: Facts, into: &At<F>, to: To) -> Done<()> {
        let path = from.path_of(name);
        let clashed = self.clashed;
        // Known before the first byte, so that a job that is stopped in the
        // middle notes what it made.
        self.waiting.push(Away { from: path, into: into.path.clone() });
        self.carrying = true;
        let copied = self.copy(from, name, facts, into, to);
        self.carrying = false;
        copied?;
        if self.clashed > clashed {
            // It goes as a whole, once the person said what becomes of the
            // names in it that were taken.
            self.settle_copies()?;
            self.later.extend(self.waiting.pop());
        }
        if self.waiting.len() >= WAITING.0 || self.waiting_bytes >= WAITING.1 {
            return self.settle();
        }
        Ok(())
    }

    pub(super) fn note_carried(
        &mut self,
        from: &str,
        seen: Seen,
        name: &str,
        how: How,
        has_others: bool,
    ) {
        let carried = Carried { seen, name: name.into(), how, has_others };
        self.carried.insert(self.hash(from), carried);
    }

    /// Notes that the copy of the folder `from` did not get its rights, so
    /// that an undo gives them to the one that it makes there.
    pub(super) fn note_other_rights(&mut self, from: &str) {
        if let Some(carried) = self.carried.get_mut(&self.hash(from)) {
            carried.has_others = true;
        }
    }

    /// Finishes everything that waits: the batch, what the ledger is to say
    /// of it, and then the old files of what was moved to another drive, once
    /// that is written out.
    pub(super) fn settle(&mut self) -> Done<()> {
        self.settle_copies()?;
        self.waiting_bytes = 0;
        let waiting = std::mem::take(&mut self.waiting);
        self.take_old(waiting)
    }

    fn settle_copies(&mut self) -> Done<()> {
        // The files in the batch are from moves too: their names are noted
        // as carried.
        self.carrying = !self.waiting.is_empty() || !self.later.is_empty();
        let flushed = self.flush();
        self.carrying = false;
        flushed
    }

    /// The same for the items that waited for an answer.
    pub(super) fn take_later(&mut self) -> Done<()> {
        let later = std::mem::take(&mut self.later);
        self.take_old(later)
    }

    fn take_old(&mut self, mut items: Vec<Away>) -> Done<()> {
        let left = self.open.left.len();
        let entered = match self.write_out_copies(&items) {
            Ok(true) => self.enter_due(),
            Ok(false) => {
                let why = self.unsaid(left);
                // A drive says only once that it lost something, and what
                // waits for an answer may be of that.
                items.append(&mut self.later);
                for item in &items {
                    // One that has no copy has a row already.
                    let Some(carried) = self.carried.get(&self.hash(&item.from)) else { continue };
                    let to = file_work::join(&item.into, &carried.name);
                    self.leave(&item.from, Some(&to), why.clone());
                }
                Ok(false)
            }
            halted => halted,
        };
        match entered {
            Ok(true) => {}
            Ok(false) => {
                let copied = self.carried.len();
                self.leave_these(&items);
                // They were counted as they were copied.
                let stay = copied - self.carried.len();
                self.pace.done = self.pace.done.saturating_sub(stay as u64);
                return Ok(());
            }
            Err(halt) => {
                self.waiting = items;
                return Err(halt);
            }
        }
        let mut items = items.into_iter();
        while let Some(item) = items.next() {
            let taken = self.take_item(&item, true);
            if taken.is_err() || self.stopping {
                self.waiting = items.collect();
                return Err(taken.err().unwrap_or(Halt::Stopped));
            }
        }
        if self.waiting.is_empty() && self.later.is_empty() {
            self.carried.clear();
        }
        Ok(())
    }

    /// Has every drive that something of the `items` went to written out: a
    /// folder can have another drive attached in it. False when one cannot be,
    /// which is said among what was left out.
    fn write_out_copies(&mut self, items: &[Away]) -> Done<bool> {
        let Some(first) = items.first() else { return Ok(true) };
        for into in Vec::from_iter(self.goals.values().cloned()) {
            if let Err(e) = self.files.write_out(&into.folder) {
                // The next call would not know of the bytes that found no
                // room, so there is no second try for them.
                if why(&e) == Why::Full {
                    self.leave(&first.from, None, Why::Full);
                } else {
                    self.failed(&first.from, None, &e)?;
                }
                return Ok(false);
            }
            self.ledger.is_out(into.id.0);
        }
        self.goals.clear();
        Ok(true)
    }

    /// Notes what was made of moves whose old files stay, since the job ends
    /// before their turn.
    pub(super) fn leave_there(&mut self) {
        let mut items = std::mem::take(&mut self.waiting);
        items.append(&mut self.later);
        self.leave_these(&items);
    }

    fn leave_these(&mut self, items: &[Away]) {
        for item in items {
            // Nothing is asked of a drive here that it could fail at but
            // reading names, and then there is less to note.
            let _ = self.take_item(item, false);
        }
    }

    fn take_item(&mut self, item: &Away, take: bool) -> Done<()> {
        let Some((folder, name)) = split(&item.from) else { return Ok(()) };
        let at = if take { self.opened(folder, &item.from, None)? } else { None };
        let take = at.is_some();
        // What stays is noted all the same.
        let again = || (0..LOOKS).find_map(|_| self.place(folder).ok());
        let Some(at) = at.or_else(again) else { return Ok(()) };
        if self.take(&at, name, &item.into, take, true)? != Went::Not {
            self.out_of_trash(&item.from);
        }
        Ok(())
    }

    /// Takes away the old file or folder `name`, whose copy is in the folder
    /// `into`, and notes the steps. Without `take`, or once the job is to
    /// stop, the old one stays and the copy is noted as made. `as_new` says
    /// that an undo makes the folder `from`, if that goes too, as it is.
    pub(super) fn take(
        &mut self,
        from: &At<F>,
        name: &str,
        into: &str,
        take: bool,
        as_new: bool,
    ) -> Done<Went> {
        let path = from.path_of(name);
        let take = take && !self.stopping;
        let Some(carried) = self.carried.remove(&self.hash(&path)) else {
            if take && !self.is_known_to_stay(&path) && self.facts_at(&path).is_some() {
                // It came after the folder it is in was copied.
                self.leave(&path, None, Why::Changed);
            }
            return Ok(Went::Not);
        };
        let copy = file_work::join(into, &carried.name);
        // Nothing goes whose copy is not seen to be there.
        let there = if take { self.copy_at(into, &carried, &path)? } else { None };
        let take = there.is_some();
        // One that stays is noted all the same.
        let Some(there) = there.or_else(|| self.facts_at(&copy)) else { return Ok(Went::Not) };
        let seen = there.seen;
        // The new one may have other rights, and an undo copies that back.
        // They are read before the last look: nothing comes between that and
        // the end of the file.
        let as_new = as_new && self.keeps_no_rights(seen);
        let has_same =
            carried.how == How::Made && !carried.has_others && !self.keeps_no_rights(seen);
        let lists = if take && there.kind == Kind::File && !has_same && !self.putting_back {
            self.tried(&path, None, |files| files.lists(&from.folder, name))?.map(Some)
        } else {
            Some(None)
        };
        let facts = if take && lists.is_some() { self.look_last(from, name, &path)? } else { None };
        let take = facts.is_some();
        let Some(facts) = facts.or_else(|| self.facts_at(&path)) else {
            // Its content is in the copy alone now.
            if carried.how == How::Made {
                self.note(Step::Made { path: copy, seen });
            }
            return Ok(Went::Not);
        };
        let as_it_was = *carried.name == *name;
        if facts.kind == Kind::Folder {
            let copy = (copy.as_str(), seen);
            let went = self.take_all((from, name, &facts), copy, &carried, take, as_new)?;
            return Ok(if went == Went::Whole && !as_it_was { Went::Renamed } else { went });
        }
        // Taking away another name of it changed its time.
        let now = self.as_numbered(&carried.seen, &facts.seen);
        let is_it = if facts.links > 1 || self.touched.contains(&facts.id()) {
            carried.seen.same_content(&now)
        } else {
            carried.seen == now
        };
        let gone = take && is_it && self.take_file(from, name, &facts)?;
        if take && !is_it {
            self.leave(&path, None, Why::Changed);
        }
        if gone
            && let Some(lists) = lists.flatten()
            && self.known_drive(from).keeps_rights()
            && !(as_new && self.is_as_new(from, &facts, &lists))
        {
            self.note(rights_step(path.clone(), &facts, lists));
        }
        match (gone, carried.how) {
            (true, How::Made) if self.putting_back => {
                self.note(Step::Back { at: path, path: copy, seen });
            }
            (true, How::Made) => self.note(Step::Moved { from: path, to: copy, seen }),
            (true, How::There) if self.putting_back => {}
            (true, How::There) => self.note(Step::Found { from: path, to: copy, seen }),
            (false, How::Made) => self.note(Step::Made { path: copy, seen }),
            (false, How::There) => {}
        }
        // Something that is on its way to the Trash goes there whole.
        self.stopping |= !self.throwing && self.listen().is_err();
        Ok(match (gone, carried.how) {
            (false, _) => Went::Not,
            (true, How::Made) if as_it_was => Went::Whole,
            (true, _) => Went::Renamed,
        })
    }

    /// See [`Job::last_look`]; none also when the file at `path` is left out.
    fn look_last(&mut self, from: &At<F>, name: &str, path: &str) -> Done<Option<Facts>> {
        loop {
            match self.last_look(from, name) {
                Ok(facts) => return Ok(facts),
                Err(e) => {
                    if self.failed(path, None, &e)? == Next::LeftOut {
                        return Ok(None);
                    }
                }
            }
        }
    }

    /// Whether the person knows, or is asked yet, why the file at `path` was
    /// not copied.
    fn is_known_to_stay(&self, path: &str) -> bool {
        let mut left = self.open.left.iter().chain(&self.settled.left);
        let hash = self.hash(path);
        self.stay_out.contains(&hash)
            || self.gone.contains(&hash)
            || self.clashes.iter().any(|met| met.is_from(path))
            // Not each has a row.
            || self.open.left_more + self.settled.left_more > 0
            || left.any(|left| is_in(&left.path, path))
    }

    /// The copy that was `carried` into the folder `into`; none when it is
    /// not there as it was made, and then the old file at `path` stays.
    fn copy_at(&mut self, into: &str, carried: &Carried, path: &str) -> Done<Option<Facts>> {
        let Some(at) = self.opened(into, path, None)? else { return Ok(None) };
        let there = self.tried(path, None, |files| files.facts(&at.folder, &carried.name))?;
        let Some(there) = there else { return Ok(None) };
        let whole =
            there.filter(|there| there.kind != Kind::File || there.seen.size == carried.seen.size);
        if whole.is_none() {
            self.leave(path, Some(&at.path_of(&carried.name)), Why::Changed);
        }
        Ok(whole)
    }

    /// Whether the file seen there is on a drive that keeps no rights.
    fn keeps_no_rights(&self, seen: Seen) -> bool {
        self.drives.get(&seen.dev).is_some_and(|(_, drive)| !drive.keeps_rights())
    }

    fn take_file(&mut self, from: &At<F>, name: &str, facts: &Facts) -> Done<bool> {
        let path = from.path_of(name);
        self.will_change(from);
        let gone = self.tried(&path, None, |files| files.remove(&from.folder, name))?;
        if facts.links > 1 {
            self.touched.insert(facts.id());
        }
        if gone.is_some() {
            self.gone.insert(self.hash(&path));
        }
        Ok(gone.is_some())
    }

    fn take_all(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        (copy, seen): (&str, Seen),
        &Carried { how, has_others, .. }: &Carried,
        take: bool,
        as_new: bool,
    ) -> Done<Went> {
        let path = from.path_of(name);
        // Only it says them, for whoever makes it again.
        let looked = from.look(self.files);
        let lists = looked.and_then(|()| self.files.lists(&from.folder, name));
        let unread = lists.as_ref().err().map(why);
        let lists = lists.ok();
        let is_bare = self.keeps_no_rights(seen);
        let as_new = as_new
            && is_bare
            && lists.as_ref().is_some_and(|lists| self.is_as_new(from, facts, lists));
        let first = self.steps.steps.len();
        let inner = if take { self.enter(from, name, Some(facts.id()))? } else { None };
        let inner = inner.map(|(inner, _)| Arc::new(inner));
        let names = match &inner {
            Some(inner) => self.tried(&path, None, |files| files.names(&inner.folder))?,
            None => None,
        };
        let take = names.is_some();
        // What stays is looked at once more, to note what was made of it.
        let looks = inner.into_iter().zip(names).next().or_else(|| {
            (0..LOOKS).find_map(|_| {
                let inner = self.place(&path).ok()?;
                let names = self.files.names(&inner.folder).ok()?;
                Some((inner, names))
            })
        });
        let Some((inner, names)) = looks else {
            if how == How::Made {
                self.note(Step::Made { path: copy.to_owned(), seen });
            }
            return Ok(Went::Not);
        };
        let mut went = Went::Whole;
        for name in names {
            went = went.max(self.take(&inner, &name, copy, take, as_new)?);
        }
        if self.joined.contains(&self.hash(copy)) {
            // What is in the copy did not all come from here.
            went = went.max(Went::Renamed);
        }
        if !take || self.stopping {
            went = Went::Not;
        }
        if went != Went::Not {
            self.will_change(from);
            let stays = unread.or_else(|| {
                let e = self.files.remove_folder(&from.folder, name).err()?;
                // Something came into it since it was read.
                let is_filled = e.raw_os_error() == Some(libc::ENOTEMPTY);
                Some(if is_filled { Why::Changed } else { why(&e) })
            });
            match stays {
                None => _ = self.gone.insert(self.hash(&path)),
                Some(why) => {
                    went = Went::Not;
                    self.leave(&path, None, why);
                }
            }
        } else if take
            && !self.stopping
            && self.clashes.iter().any(|met| met.choice.is_none() && met.is_from(&path))
        {
            // It is empty once the person said what becomes of that.
            self.hollow.push(path.clone());
        }
        let keeps_rights = self.known_drive(from).keeps_rights();
        let has_lists = lists.as_ref().is_some_and(|lists| *lists != Lists::default());
        let rights = lists.map(|lists| rights_step(path.clone(), facts, lists));
        let rights = rights.filter(|_| went != Went::Not && !self.putting_back && keeps_rights);
        if how == How::Made {
            let steps = if self.again {
                // Some of it may have gone before the drive did.
                let mut steps = self.steps.take_those_of(&path, copy);
                steps.retain(|step| !matches!(step, Step::New { path, .. } if path == copy));
                if steps.iter().any(|step| !is_as_it_was(step, &path, copy)) {
                    went = went.max(Went::Renamed);
                }
                steps
            } else {
                self.steps.split_off(first)
            };
            if went == Went::Whole {
                // All of it is there as it was, so all of its steps are one,
                // but for the rights it had, if it has others there.
                let own = rights.filter(|_| (has_others || is_bare) && !as_new);
                let rights = steps.into_iter().filter(is_of_rights);
                rights.chain(own).for_each(|step| self.note(step));
                let to = copy.to_owned();
                self.note(if self.putting_back {
                    Step::Back { at: path, path: to, seen }
                } else {
                    Step::Moved { from: path, to, seen }
                });
                return Ok(went);
            }
            // It goes last when this is undone, if it is empty then.
            self.note(Step::New { path: copy.to_owned(), seen });
            steps.into_iter().for_each(|step| self.note(step));
        }
        if went != Went::Not && !self.putting_back {
            // One that is made there again has its mode from the step below.
            let rights = rights.filter(|_| has_lists || from.handed().is_some());
            rights.into_iter().for_each(|step| self.note(step));
            self.note(Step::Gone { path, folder: true, mode: facts.mode });
        }
        Ok(if went == Went::Whole { Went::Renamed } else { went })
    }

    /// The file at `path` as it is now.
    pub(super) fn seen_at(&mut self, path: &str) -> Option<Seen> {
        self.facts_at(path).map(|facts| facts.seen)
    }

    pub(super) fn facts_at(&mut self, path: &str) -> Option<Facts> {
        let (folder, name) = split(path)?;
        // A step that is not noted is one that cannot be undone, so one
        // failed look is not the last.
        (0..LOOKS).find_map(|_| {
            let at = self.place(folder).ok()?;
            self.files.facts(&at.folder, name).ok()
        })?
    }
}

/// Whether a file that root moves as it is from the folder `from` to `into`
/// could be written there by somebody who cannot write to another file in
/// there: its owner, whom its mode and lists name, or whoever has it open or
/// has another name of it. A copy has none of these.
fn is_opened<F: Files>(from: &Place<F>, into: &Place<F>) -> bool {
    // A new name in its own folder changes nothing.
    if from.id == into.id {
        return false;
    }
    // The system does what its settings say, whoever a file in there belongs
    // to, and a folder of root's elsewhere may hold anyone's.
    if places::is_of_settings(&from.path) != places::is_of_settings(&into.path) {
        return true;
    }
    // A mode without the group's bit says that no list lets anyone write.
    let is_theirs_alone = from.owner == into.owner && from.mode & 0o022 == 0;
    into.mode & 0o002 == 0 && !is_theirs_alone
}

/// Whether `step`, one of a move of the folder `path` to `copy`, says no more
/// than that something is in the one as it was in the other.
fn is_as_it_was(step: &Step, path: &str, copy: &str) -> bool {
    match step {
        Step::Moved { from, to, .. } => from.strip_prefix(path) == to.strip_prefix(copy),
        step => is_of_rights(step),
    }
}

fn is_of_rights(step: &Step) -> bool {
    matches!(step, Step::Rights { .. })
}

/// `items`, each of which gets another name in its own folder, in an order
/// in which a name that one of them has now is free before another gets it.
/// Where names go around in a circle one of them has the name `spare`
/// gives it meanwhile.
pub(super) fn in_turn(items: &[Item], mut spare: impl FnMut(&str) -> String) -> Vec<Item> {
    let paths = items.iter().enumerate().map(|(at, item)| (item.path.as_str(), at));
    let by_path: HashMap<&str, usize> = paths.collect();
    let mut turn = Vec::with_capacity(items.len());
    let mut taken = vec![false; items.len()];
    for start in 0..items.len() {
        // The one that has this one's new name goes first, and so on.
        let mut line = Vec::new();
        let mut at = Some(start).filter(|&start| !taken[start]);
        while let Some(this) = at.filter(|&this| !taken[this]) {
            taken[this] = true;
            line.push(items[this].clone());
            at = items[this].to.as_deref().and_then(|to| by_path.get(to).copied());
        }
        if at == Some(start) && line.len() > 1 {
            // The last one goes to where the first one is.
            let away = join_above(&line[0].path, &spare(&line[0].path));
            turn.push(Item { to: Some(away.clone()), ..line[0].clone() });
            line[0] = Item { path: away, seen: None, ..line[0].clone() };
        }
        turn.extend(line.into_iter().rev());
    }
    turn
}

/// `name` in the folder that `path` is in.
fn join_above(path: &str, name: &str) -> String {
    split(path).map_or_else(|| name.to_owned(), |(folder, _)| file_work::join(folder, name))
}

#[cfg(test)]
mod tests {
    use file_work::plan::Item;

    use super::in_turn;

    #[test]
    fn a_name_is_free_before_another_gets_it() {
        let turn = |items: &[(&str, &str)]| {
            let item =
                |&(from, to): &(&str, &str)| Item::going(format!("/h/{from}"), format!("/h/{to}"));
            let items: Vec<Item> = items.iter().map(item).collect();
            let turn = in_turn(&items, |_| "spare".into());
            let name = |path: &str| path["/h/".len()..].to_owned();
            let pair = |item: &Item| name(&item.path) + ">" + &name(item.to.as_deref().unwrap());
            turn.iter().map(pair).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(turn(&[("1", "2"), ("2", "3"), ("3", "4")]), "3>4 2>3 1>2");
        assert_eq!(turn(&[("2", "3"), ("1", "2")]), "2>3 1>2");
        assert_eq!(turn(&[("a", "b"), ("b", "a")]), "a>spare b>a spare>b");
        assert_eq!(
            turn(&[("x", "y"), ("a", "b"), ("b", "c"), ("c", "a")]),
            "x>y a>spare c>a b>c spare>b"
        );
        assert_eq!(turn(&[("a", "a")]), "a>a");
    }
}
