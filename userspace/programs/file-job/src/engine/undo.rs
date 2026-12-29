// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Undoing what another job did, last step first. A step is only undone
//! while the file still is the one it left: what the person did since is
//! never touched. Each step undone is a step that can be undone, so doing
//! it all again is the same thing once more.

use std::sync::Arc;

use file_work::plan::{Item, Moment, Seen, Step};
use file_work::said::Why;
use file_work::split;

use super::copy::{Taken, To, is_like};
use super::make::{give_file, give_folder, nothing};
use super::{At, DEPTH_MAX, Done, Halt, Job, Next};
use crate::files::{Facts, Files, Kind, Lists, NewRights};
use crate::talk::Talk;

/// How many steps on a drive that can go are undone before it is written
/// out.
const AT_ONCE: usize = 64;

impl<F: Files, T: Talk> Job<'_, F, T> {
    pub(super) fn undo(&mut self, mut steps: Vec<Step>) -> Done<()> {
        self.pace.of = steps.len() as u64;
        let done = self.undo_all(&mut steps);
        // Those it was stopped before were taken before the others, and a
        // folder that had something else in it goes last.
        self.rest.extend(steps.into_iter().rev());
        self.rest.extend(self.full.take().unwrap_or_default());
        self.rest.reverse();
        // Whoever goes on with them does not know what this undo gave
        // another number.
        let mut rest = std::mem::take(&mut self.rest);
        for step in &mut rest {
            if let Step::Rights { path, seen, .. } = step
                && let Some(facts) = self.facts_at(path)
                && self.is_put_back(path, &facts, seen)
            {
                *seen = facts.seen;
            }
        }
        self.rest = rest;
        done
    }

    fn undo_all(&mut self, steps: &mut Vec<Step>) -> Done<()> {
        // What was undone but may come back with a drive that goes.
        let mut undone = Vec::new();
        loop {
            match self.undo_some(steps, &mut undone) {
                Err(Halt::Again) => {
                    self.start_over();
                    self.rest.truncate(self.rest_settled);
                    if let Some(full) = &mut self.full {
                        full.retain(|step| !undone.contains(step));
                    }
                    steps.extend(undone.drain(..).rev());
                }
                Ok(()) => match self.full.take() {
                    // By now what else was put into them may be out.
                    Some(full) if !full.is_empty() => steps.extend(full.into_iter().rev()),
                    _ => return Ok(()),
                },
                ended => return ended,
            }
        }
    }

    fn undo_some(&mut self, steps: &mut Vec<Step>, undone: &mut Vec<Step>) -> Done<()> {
        let is_packing = is_packing(steps);
        while let Some(step) = steps.last() {
            self.listen()?;
            if !((self.again || self.plan.going_on) && self.is_undone(step)) {
                let left = self.open.left.len() as u64 + self.open.left_more;
                self.undo_one(step)?;
                self.settle()?;
                if self.open.left.len() as u64 + self.open.left_more > left {
                    self.rest.push(step.clone());
                    self.is_only_copy |= is_packing;
                }
            }
            self.putting_back = false;
            if let Step::Gone { path, .. }
            | Step::Moved { from: path, .. }
            | Step::Found { from: path, .. }
            | Step::Trashed { from: path, .. } = step
            {
                self.renewed.insert(path.clone());
            }
            undone.extend(steps.pop());
            if undone.len() >= AT_ONCE || steps.is_empty() {
                self.save()?;
            }
            if self.is_settled() {
                undone.clear();
                self.rest_settled = self.rest.len();
                self.keep();
            }
        }
        Ok(())
    }

    /// Whether `step` is undone already, as it may be after a drive went.
    fn is_undone(&mut self, step: &Step) -> bool {
        let mut there = |path: &str| self.facts_at(path).is_some();
        match step {
            Step::Made { path, .. } | Step::New { path, .. } | Step::Back { path, .. } => {
                !there(path)
            }
            Step::Gone { path, .. } | Step::Found { from: path, .. } => there(path),
            Step::Moved { from, to, .. } | Step::Trashed { from, at: to, .. } => {
                there(from) && !there(to)
            }
            // Once more does no harm.
            Step::Pointed { .. } | Step::Rights { .. } => false,
        }
    }

    fn undo_one(&mut self, step: &Step) -> Done<()> {
        match step {
            Step::Made { path, .. } if self.is_only_copy => {
                self.leave(path, None, Why::NotBack);
                Ok(())
            }
            Step::Made { path, seen } | Step::Back { path, seen, .. } => self.take_back(path, seen),
            Step::New { path, seen } => self.take_new(path, seen),
            Step::Gone { path, folder, mode } => self.make_again(path, *folder, *mode),
            Step::Moved { from, to, seen } => {
                let Some((at, name, facts)) = self.still_there(to, Some(from), seen)? else {
                    return Ok(());
                };
                let Some((into, new)) = self.back_to(to, from)? else { return Ok(()) };
                self.move_to(&at, &name, facts, &into, new)
            }
            Step::Found { from, to, seen } => {
                let Some((at, name, facts)) = self.still_there(to, Some(from), seen)? else {
                    return Ok(());
                };
                let Some((into, new)) = self.back_to(to, from)? else { return Ok(()) };
                self.copy(&at, &name, facts, &into, new)
            }
            Step::Trashed { from, at, seen } => {
                if self.still_there(at, Some(from), seen)?.is_none() {
                    return Ok(());
                }
                self.putting_back = true;
                self.put_back(&Item::going(at.as_str(), from.as_str()))
            }
            Step::Pointed { path, to, seen } => {
                let Some((at, name, facts)) = self.still_there(path, None, seen)? else {
                    return Ok(());
                };
                self.point(&at, &name, &facts, to)
            }
            Step::Rights { path, seen, owner, group, mode, access, inherited } => {
                self.pace.at(path);
                let Some((at, name, facts)) = self.source(&Item::new(path))? else {
                    return Ok(());
                };
                if !facts.seen.same_file(seen) && !self.is_put_back(path, &facts, seen) {
                    self.leave(path, None, Why::Changed);
                    return Ok(());
                }
                let lists = self.tried(path, None, |files| files.lists(&at.folder, &name))?;
                let Some(lists) = lists else { return Ok(()) };
                let old = Lists { access: access.clone(), inherited: inherited.clone() };
                // What was copied back belongs to whoever did that, who cannot
                // give it away.
                let gives = self.as_root() || facts.seen.same_file(seen);
                let differs = |old: u32, now: u32| (gives && old != now).then_some(old);
                let owner = differs(*owner, facts.owner.0);
                let group = differs(*group, facts.owner.1);
                // It is as it was already where its drive keeps no rights.
                if (owner, group, *mode, &old) == (None, None, facts.mode, &lists) {
                    self.count();
                    return Ok(());
                }
                let rights = NewRights { owner, group, mode: *mode, lists: old };
                self.set_rights(&at, &name, &facts, lists, &rights)
            }
        }
    }

    /// The file at `path` if it still is the one that a step left there;
    /// none when it is left out, or gone.
    fn still_there(
        &mut self,
        path: &str,
        to: Option<&str>,
        seen: &Seen,
    ) -> Done<Option<(At<F>, String, Facts)>> {
        self.pace.at(path);
        let Some((at, name, facts)) = self.source(&Item::new(path))? else { return Ok(None) };
        if !facts.seen.same_file(seen) && !self.is_renewed(path, &facts, seen) {
            self.leave(path, to, Why::Changed);
            return Ok(None);
        }
        Ok(Some((at, name, facts)))
    }

    /// Whether the file at `path` is the one a step left there, but with
    /// other numbers: its drive was taken out and put in again, it is on a
    /// drive of another computer, whose files keep a number only for a while,
    /// or this undo took it back there from another drive.
    fn is_renewed(&self, path: &str, facts: &Facts, seen: &Seen) -> bool {
        if !is_like(seen, &facts.seen) {
            return false;
        }
        // Anyone could make such a file on another drive, for a job as root
        // to take.
        let came_again = facts.seen.dev != seen.dev && facts.seen.ino == seen.ino;
        if !self.as_root() && (came_again || self.is_remote(facts.seen.dev)) {
            return true;
        }
        let mut at = Some(path);
        while let Some(path) = at {
            if self.renewed.contains(path) {
                return true;
            }
            at = split(path).map(|(above, _)| above);
        }
        false
    }

    /// Whether the file at `path` came back there by this undo. Its time may
    /// be that of its like, which the job had found and left as it was.
    fn is_put_back(&self, path: &str, facts: &Facts, seen: &Seen) -> bool {
        let now = &facts.seen;
        let is_like = now.folder == seen.folder && (seen.folder || now.size == seen.size);
        let is_own = is_like && self.given.contains_key(&self.hash(path));
        is_own || self.is_renewed(path, facts, seen)
    }

    /// The folder that `to` is in, for the file at `of` to go back to.
    fn back_to(&mut self, of: &str, to: &str) -> Done<Option<(At<F>, To)>> {
        self.target(&Item::going(of, to))
    }

    /// Puts what a job made in the Trash. A file with something else in it
    /// is the person's own by now, and a folder that one is in stays for it.
    fn take_back(&mut self, path: &str, seen: &Seen) -> Done<()> {
        let Some((at, name, facts)) = self.still_there(path, None, seen)? else { return Ok(()) };
        let same = facts.seen.same_content(seen) || self.is_renewed(path, &facts, seen);
        if facts.kind != Kind::Folder && !same {
            self.leave(path, None, Why::Changed);
            return Ok(());
        }
        // A drive that notes only when a content was changed says here when
        // the job ended, unless it was looked at again since.
        if facts.kind == Kind::Folder
            && seen.changed != seen.modified
            && self.has_newer((&at, &name, &facts), seen.changed, 0)?
        {
            return Ok(());
        }
        match self.throw_away(&at, &name, &facts)? {
            Ok(_) => self.count(),
            Err(why) => self.leave(path, None, why),
        }
        Ok(())
    }

    /// Whether a file in the folder `name` was changed or came there after
    /// `ended`. That is said of the first one, or why it is not known.
    fn has_newer(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        ended: Moment,
        depth: usize,
    ) -> Done<bool> {
        self.listen()?;
        let path = from.path_of(name);
        if depth > DEPTH_MAX {
            self.leave(&path, None, Why::TooDeep);
            return Ok(true);
        }
        let Some((inner, _)) = self.enter(from, name, Some(facts.id()))? else { return Ok(true) };
        let inner = Arc::new(inner);
        let names = self.tried(&path, None, |files| files.names(&inner.folder))?;
        let Some(names) = names else { return Ok(true) };
        for name in names {
            let path = inner.path_of(&name);
            let facts = self.tried(&path, None, |files| files.facts(&inner.folder, &name))?;
            let Some(facts) = facts else { return Ok(true) };
            // What is gone is not newer, and what is on another drive stays
            // in any case.
            let Some(facts) = facts.filter(|facts| facts.id().0 == from.id.0) else { continue };
            if facts.kind == Kind::Folder {
                if self.has_newer((&inner, &name, &facts), ended, depth + 1)? {
                    return Ok(true);
                }
            } else if facts.seen.changed > ended {
                self.leave(&path, None, Why::Changed);
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Takes away an empty file or folder that a job made, if nothing is in
    /// it yet.
    fn take_new(&mut self, path: &str, seen: &Seen) -> Done<()> {
        let Some((at, name, facts)) = self.still_there(path, None, seen)? else { return Ok(()) };
        let folder = facts.kind == Kind::Folder;
        let same = facts.seen.same_content(seen) || self.is_renewed(path, &facts, seen);
        if !(folder || same && facts.seen.size == 0) {
            self.leave(path, None, Why::Changed);
            return Ok(());
        }
        // Of a file nothing is read after the last look: what somebody writes
        // into it meanwhile is not to go.
        let rights = if folder {
            self.tried(path, None, |files| at.rights_to_note(files, &name, &facts))?
        } else {
            Some(None)
        };
        let Some(rights) = rights else { return Ok(()) };
        self.will_change(&at);
        loop {
            let gone = if folder {
                self.files.remove_folder(&at.folder, &name)
            } else {
                self.files.remove(&at.folder, &name)
            };
            let Err(e) = gone else { break };
            if e.raw_os_error() == Some(libc::ENOTEMPTY) {
                match &mut self.full {
                    Some(full) => full.push(Step::New { path: path.to_owned(), seen: *seen }),
                    None => self.leave(path, None, Why::Changed),
                }
                return Ok(());
            }
            if self.failed(path, None, &e)? == Next::LeftOut {
                return Ok(());
            }
        }
        self.forget_thrown(path);
        rights.into_iter().for_each(|step| self.note(step));
        self.note(Step::Gone { path: path.to_owned(), folder, mode: facts.mode & 0o7777 });
        self.count();
        Ok(())
    }

    /// Makes an empty file or folder that a job took away.
    fn make_again(&mut self, path: &str, folder: bool, mode: u32) -> Done<()> {
        self.pace.at(path);
        let Some((above, name)) = split(path) else { return Ok(()) };
        let Some(at) = self.opened(above, path, None)? else { return Ok(()) };
        let owner = self.as_root().then_some(at.owner);
        let make = |files: &F, at: &F::Folder, new: &str| {
            if folder {
                files.make_folder(at, new, 0o700)?;
                give_folder(files, at, new, Some(mode), owner)
            } else {
                give_file(files, &files.create(at, new, 0o600)?, Some(mode), owner)
            }
        };
        let mut to = To::new(name);
        let facts = nothing(if folder { Kind::Folder } else { Kind::File });
        if self.take_name((&at, name, &facts), &at, &mut to, &make)? == Taken::Yes {
            if let Some(seen) = self.seen_at(path) {
                self.touched.insert((seen.dev, seen.ino));
                self.note(Step::New { path: path.to_owned(), seen });
            }
            self.count();
        }
        Ok(())
    }
}

/// Whether these are the steps of a packing whose files went to the Trash.
/// Of all others that make a file none does nothing but throw away after.
fn is_packing(steps: &[Step]) -> bool {
    match steps.split_first() {
        Some((Step::Made { seen, .. }, others)) => {
            !seen.folder
                && !others.is_empty()
                && !others.iter().any(|step| matches!(step, Step::Made { .. }))
        }
        _ => false,
    }
}
