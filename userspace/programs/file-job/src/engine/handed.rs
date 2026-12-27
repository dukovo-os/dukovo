// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which rights a copy gets, and what only gets another place.
//!
//! What a shared folder hands down: its access list for new files names whom
//! it is shared with, and what is copied or moved into it is theirs to use as
//! well. The rights that it came with were for the place it was in.
//!
//! A copy gets them as it is made. What only gets another name is given
//! them first, where it is, so that a job that was cut off in between finds
//! it there and does both again. What it had is said before that, for the
//! undo.
//!
//! A folder that others are let through to something in it has a list as
//! well, which names nobody and has nothing for everybody. What comes into it
//! keeps the rights it came with, but for everybody's: that is enough at the
//! top, as nobody comes any further.

use std::io;
use std::sync::Arc;

use acl::{Acl, Entry, NO_ID, Tag};
use file_work::lines::grouped;
use file_work::plan::Step;
use file_work::said::{NotKept, Report};
use file_work::split;

use super::clashes::Over;
use super::copy::To;
use super::rights::mode_of;
use super::{At, DEPTH_MAX, Done, Job, Place};
use crate::files::{Facts, Files, Kind, Lists, NewRights};
use crate::talk::Talk;

/// The access list that a folder has for what is made in it.
#[derive(Debug)]
pub(super) struct Handed {
    list: Acl,
    /// The group of the folder.
    group: u32,
    /// Whether what is made in it belongs to that group.
    gives_group: bool,
}

/// What a folder does to the rights of what comes into it.
#[derive(Clone, Debug, Default)]
pub(super) struct Down {
    /// The list that it hands down, if it names somebody.
    handed: Option<Arc<Handed>>,
    /// Whether it takes everybody's part from what is put into it.
    closes: bool,
}

/// The rights that a copy gets: those of what it is a copy of, if nothing
/// here says otherwise.
#[derive(Clone, Debug)]
pub(super) struct Gets {
    /// What the folder hands down, if that is for this copy.
    pub(super) handed: Option<Arc<Handed>>,
    /// Whether the folder it is in gives it others as it is made, which it is
    /// not to have.
    pub(super) instead: bool,
    /// Whether it is to have those of a new file, since the drive that it
    /// comes from keeps none.
    pub(super) as_new: bool,
}

impl Handed {
    /// What a folder with the list `value` hands down; none for a list that
    /// is not whole.
    fn of(value: &[u8], (group, mode): (u32, u32)) -> Option<Handed> {
        let list = Acl::from_value(value).filter(|list| list.missing().is_none())?;
        Some(Handed { list, group, gives_group: mode & 0o2000 != 0 })
    }

    /// The permissions of a copy that was made in the folder of something
    /// with this `mode`.
    pub(super) fn mode(&self, mode: u32) -> u32 {
        mode_of(&self.list) & most(mode)
    }

    /// The rights that what `facts` are of has in the folder when it comes
    /// there with its owner and its group.
    fn rights(&self, facts: &Facts) -> NewRights {
        let mut list = self.list.clone();
        if facts.owner.1 != self.group {
            // What the list gives the group it gives the folder's.
            let perm = |tag| list.get(tag, NO_ID).map_or(0, |entry| entry.perm);
            let (theirs, others) = (perm(Tag::GroupObj), perm(Tag::Other));
            list.set(Entry { tag: Tag::GroupObj, id: NO_ID, perm: others });
            if self.gives_group && list.get(Tag::Group, self.group).is_none() {
                list.set(Entry { tag: Tag::Group, id: self.group, perm: theirs });
                if list.mask().is_none() {
                    list.set(Entry { tag: Tag::Mask, id: NO_ID, perm: list.calc_mask() });
                }
            }
        }
        let folder = facts.kind == Kind::Folder;
        let inherited = folder.then(|| list.to_value());
        let limit = if list.mask().is_some() { Tag::Mask } else { Tag::GroupObj };
        for tag in [Tag::UserObj, limit, Tag::Other] {
            if let Some(&entry) = list.get(tag, NO_ID) {
                list.set(Entry { perm: entry.perm & (most(facts.mode) & 7) as u8, ..entry });
            }
        }
        // A program does not run as its owner for people it was not made for.
        let high = facts.mode & if folder { 0o7000 } else { 0o1000 };
        let access = (!list.is_base()).then(|| list.to_value());
        let mode = high | mode_of(&list);
        NewRights { owner: None, group: None, mode, lists: Lists { access, inherited } }
    }
}

/// The most that the list of a shared folder can give anyone of a file with
/// this `mode`: what its owner may, so that one that is only to be read is
/// so for all, and to run it if anyone could.
pub(super) fn most(mode: u32) -> u32 {
    let most = mode >> 6 & 6 | u32::from(mode & 0o111 != 0);
    most << 6 | most << 3 | most
}

/// What a program asks for as it makes a file or folder.
pub(super) fn as_new(kind: Kind) -> u32 {
    if kind == Kind::Folder { 0o777 } else { 0o666 }
}

impl<F: Files> Place<F> {
    /// Reads what it hands down, once.
    pub(super) fn look(&self, files: &F) -> io::Result<()> {
        if self.down.get().is_none() {
            let of = |list: Vec<u8>| Handed::of(&list, (self.owner.1, self.mode));
            let handed = files.inherited(&self.folder)?.and_then(of);
            let closes = |handed: &Handed| {
                let others = handed.list.get(Tag::Other, NO_ID);
                !handed.list.has_named() && others.is_some_and(|entry| entry.perm == 0)
            };
            self.down.get_or_init(|| match handed {
                Some(handed) if closes(&handed) => Down { handed: None, closes: true },
                handed => Down { handed: handed.map(Arc::new), closes: false },
            });
        }
        Ok(())
    }

    /// The step that says which rights the folder `name` in it has, before
    /// that goes; none if one that is made there again gets the same, but for
    /// its mode, which the step for its end says.
    pub(super) fn rights_to_note(
        &self,
        files: &F,
        name: &str,
        facts: &Facts,
    ) -> io::Result<Option<Step>> {
        let lists = files.lists(&self.folder, name)?;
        self.look(files)?;
        let may_differ = lists != Lists::default() || self.handed().is_some() || self.closes();
        Ok(may_differ.then(|| rights_step(self.path_of(name), facts, lists)))
    }

    /// What it hands down, as far as that was looked at.
    pub(super) fn handed(&self) -> Option<&Arc<Handed>> {
        self.down.get()?.handed.as_ref()
    }

    /// Whether it takes everybody's part from what is put into it, as far as
    /// that was looked at.
    pub(super) fn closes(&self) -> bool {
        self.down.get().is_some_and(|down| down.closes)
    }
}

/// A file or folder as it was before it got the rights of the folder that it
/// goes to.
pub(super) struct Old {
    path: String,
    facts: Facts,
    lists: Lists,
}

impl Old {
    /// The rights it had, without everybody's.
    fn closed(&self) -> NewRights {
        let Lists { access, inherited } = self.lists.clone();
        let access = access.map(|list| match Acl::from_value(&list) {
            Some(mut access) => {
                access.set(Entry { tag: Tag::Other, id: NO_ID, perm: 0 });
                access.to_value()
            }
            None => list,
        });
        let mode = self.facts.mode & !7;
        NewRights { owner: None, group: None, mode, lists: Lists { access, inherited } }
    }

    fn step(&self) -> Step {
        rights_step(self.path.clone(), &self.facts, self.lists.clone())
    }
}

/// The step that says which rights the file at `path`, which `facts` are of,
/// had.
pub(super) fn rights_step(path: String, facts: &Facts, lists: Lists) -> Step {
    let (seen, mode, (owner, group)) = (facts.seen, facts.mode, facts.owner);
    let Lists { access, inherited } = lists;
    Step::Rights { path, seen, owner, group, mode, access, inherited }
}

impl<F: Files, T: Talk> Job<'_, F, T> {
    /// The rights that a copy of the file at `path`, in the folder `from`,
    /// gets in `into`: one answer for all that is in a copied folder. None
    /// when the file is left out.
    pub(super) fn gets(&mut self, path: &str, from: &At<F>, into: &At<F>) -> Done<Option<Gets>> {
        if into.gets.is_none() {
            let looked = self.tried(path, None, |files| {
                into.look(files)?;
                if into.handed().is_some() { from.look(files) } else { Ok(()) }
            })?;
            if looked.is_none() {
                return Ok(None);
            }
        }
        Ok(Some(self.known_gets(from, into)))
    }

    /// The same once it was asked for.
    pub(super) fn known_gets(&mut self, from: &Place<F>, into: &Place<F>) -> Gets {
        let as_new = !self.known_drive(from).keeps_rights();
        if let Some(gets) = &into.gets {
            return Gets { as_new, ..gets.clone() };
        }
        // Root's copies belong to whoever has the folder, and have nothing of
        // what the old ones were.
        let is_roots = self.as_root() && !self.keeps();
        let is_handed = as_new || is_roots || self.hands_down(from, into);
        let handed = into.handed().filter(|_| is_handed).cloned();
        Gets { instead: into.handed().is_some() && handed.is_none(), handed, as_new }
    }

    /// Whether the rights of `facts` and `lists`, of something in the folder
    /// `at`, are those that it would have if it was made there now.
    pub(super) fn is_as_new(&self, at: &Place<F>, facts: &Facts, lists: &Lists) -> bool {
        if at.look(self.files).is_err() {
            return false;
        }
        let new = as_new(facts.kind);
        // A folder has it from the one it is in that its group goes on.
        let high = if facts.kind == Kind::Folder { at.mode & 0o2000 } else { 0 };
        match at.handed() {
            Some(handed) => {
                let new = handed.rights(&Facts { mode: new, ..*facts });
                let is_groups = facts.owner.1 == handed.group;
                is_groups && (facts.mode, lists) == (high | new.mode, &new.lists)
            }
            None if at.closes() => false,
            None => facts.mode == high | new & !self.umask && *lists == Lists::default(),
        }
    }

    /// Whether everything is to be as it was before.
    fn keeps(&self) -> bool {
        self.undoing() || self.putting_back || self.throwing
    }

    /// Whether what goes from the folder `from` to `into` gets other rights.
    /// Not where both are shared in the same way: a file in there that was
    /// closed to the others stays closed.
    fn hands_down(&self, from: &Place<F>, into: &Place<F>) -> bool {
        let is_same = |to: &Handed| from.handed().is_some_and(|from| from.list == to.list);
        !self.keeps() && from.id != into.id && into.handed().is_some_and(|to| !is_same(to))
    }

    /// Gives the file or folder `name`, with all in it, the rights that it
    /// is to have in `into`, before it goes there, and gives those it had.
    /// None when it is left out.
    pub(super) fn hand_down(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        (into, to): (&At<F>, &To),
    ) -> Done<Option<Vec<Old>>> {
        if self.gets(&from.path_of(name), from, into)?.is_none() {
            return Ok(None);
        }
        let handed = into.handed().filter(|_| self.hands_down(from, into));
        let closes = into.closes() && facts.mode & 7 != 0 && !self.keeps() && from.id != into.id;
        if handed.is_none() && !closes {
            return Ok(Some(Vec::new()));
        }
        // Where the name is taken the person is asked first.
        let asks = !to.free && to.over == Over::Nothing;
        if asks && matches!(self.files.facts(&into.folder, &to.name), Ok(Some(_))) {
            return Ok(Some(Vec::new()));
        }
        let mut old = Vec::new();
        if handed.is_some() {
            self.read_rights((from, name, facts), into, 0, &mut old)?;
        } else if self.may_hand_down(facts, into)
            && let Ok(lists) = self.files.lists(&from.folder, name)
        {
            old.push(Old { path: from.path_of(name), facts: *facts, lists });
        }
        for steps in grouped(old.iter().map(Old::step).collect(), Step::size) {
            self.talk.say(Report::Steps(steps));
        }
        // From the inside out: a folder that its owner cannot open any more
        // is the last one.
        for old in old.iter().rev() {
            let rights = handed.map_or_else(|| old.closed(), |handed| handed.rights(&old.facts));
            if !self.set_quietly(&old.path, &old.facts, &rights) {
                // It may have been changed in part.
                self.take_rights_back(std::slice::from_ref(old));
                self.not_kept(vec![NotKept::Rights]);
            }
        }
        Ok(Some(old))
    }

    /// Gives what did not go after all the rights back that it had.
    pub(super) fn take_rights_back(&mut self, old: &[Old]) {
        for Old { path, facts, lists } in old.iter().rev() {
            self.set_quietly(path, facts, &as_it_was(facts, lists));
        }
    }

    /// Reads the rights of `name` and of all in it, each folder before what
    /// it holds, where the folder `into` hands down others.
    fn read_rights(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        into: &At<F>,
        depth: usize,
        old: &mut Vec<Old>,
    ) -> Done<()> {
        self.listen()?;
        let Some(handed) = into.handed() else { return Ok(()) };
        // What cannot be looked at stays as it is: what that comes of stops
        // the move too, or is somebody else's.
        if self.may_hand_down(facts, into)
            && let Ok(lists) = self.files.lists(&from.folder, name)
        {
            let rights = handed.rights(facts);
            if (rights.mode, &rights.lists) != (facts.mode, &lists) {
                old.push(Old { path: from.path_of(name), facts: *facts, lists });
            }
        }
        if facts.kind != Kind::Folder || depth >= DEPTH_MAX {
            return Ok(());
        }
        let Ok(folder) = self.files.enter(&from.folder, name) else { return Ok(()) };
        let Ok(names) = self.files.names(&folder) else { return Ok(()) };
        let inner = Arc::new(Place::new(folder, from.path_of(name), facts));
        for name in names {
            let Ok(Some(facts)) = self.files.facts(&inner.folder, &name) else { continue };
            if facts.id().0 == inner.id.0 {
                self.read_rights((&inner, &name, &facts), into, depth + 1, old)?;
            }
        }
        Ok(())
    }

    /// Whether the rights of what `facts` are of are this job's to change
    /// when it goes to `into`. Root does it for whoever has that folder, with
    /// what is theirs already, and with no file that has another name, which
    /// could be of anything.
    fn may_hand_down(&self, facts: &Facts, into: &Place<F>) -> bool {
        let is_theirs = if self.as_root() {
            let is_one = facts.kind == Kind::Folder || facts.links == 1;
            facts.owner.0 == into.owner.0 && is_one && self.is_trusted(facts)
        } else {
            facts.owner.0 == self.plan.person.uid
        };
        is_theirs && matches!(facts.kind, Kind::File | Kind::Folder)
    }

    /// Has the file at `path`, which `facts` are of, have `rights`. False
    /// when it has those it had.
    fn set_quietly(&mut self, path: &str, facts: &Facts, rights: &NewRights) -> bool {
        let Some((folder, name)) = split(path) else { return false };
        let Ok(at) = self.place(folder) else { return false };
        self.will_change(&at);
        self.touched.insert(facts.id());
        self.files.set_rights(&at.folder, name, facts.id(), rights).is_ok()
    }
}

/// The rights that a file had when `facts` and `lists` were read.
fn as_it_was(facts: &Facts, lists: &Lists) -> NewRights {
    NewRights { owner: None, group: None, mode: facts.mode, lists: lists.clone() }
}

#[cfg(test)]
mod tests {
    use acl::{Acl, NO_ID, Tag};

    use super::{Entry, Handed, Kind};
    use crate::engine::make::nothing;
    use crate::files::Facts;

    /// What a folder of the group 50 with this mode, whose list names nobody,
    /// gives a file or folder of the group 1000.
    fn given(folder: u32, kind: Kind, mode: u32) -> (u32, Acl) {
        let handed = Handed::of(&Acl::from_mode(0o775).to_value(), (50, folder)).unwrap();
        let rights = handed.rights(&Facts { mode, owner: (1000, 1000), ..nothing(kind) });
        let list = rights.lists.access.and_then(|list| Acl::from_value(&list));
        (rights.mode, list.unwrap_or_else(|| Acl::from_mode(rights.mode)))
    }

    #[test]
    fn what_the_list_gives_the_group_is_not_for_the_group_of_the_file() {
        // It keeps its group, which then has what everyone else has.
        assert_eq!(given(0o775, Kind::File, 0o640), (0o644, Acl::from_mode(0o644)));
        // A folder that gives its group on gives that what the list says.
        let (mode, list) = given(0o2775, Kind::File, 0o640);
        let perm = |tag, id| list.get(tag, id).map(|entry: &Entry| entry.perm);
        assert_eq!(perm(Tag::Group, 50), Some(7));
        assert_eq!(perm(Tag::GroupObj, NO_ID), Some(5));
        assert_eq!((mode, perm(Tag::Mask, NO_ID)), (0o664, Some(6)));
    }

    #[test]
    fn a_program_does_not_run_as_its_owner_for_people_it_was_not_made_for() {
        assert_eq!(given(0o775, Kind::File, 0o6755).0, 0o755);
        assert_eq!(given(0o775, Kind::Folder, 0o2700).0, 0o2755);
    }
}
