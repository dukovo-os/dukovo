// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who may use a file: the words of its properties as a mode and an access
//! list (ADR 0213).

use std::borrow::Cow;
use std::sync::Arc;

use acl::{Acl, Entry, NO_ID, Tag};
use file_work::plan::{Item, May, Rights, Whom};
use file_work::said::Why;

use super::handed::rights_step;
use super::{At, DEPTH_MAX, Done, Job};
use crate::files::{Facts, Files, Kind, Lists, NewRights};
use crate::talk::Talk;

/// The bits that have a program run as its owner or group.
const AS_OWNER: u32 = 0o6000;
/// What is made in a folder that closes what is in it: as anywhere else, but
/// for everybody's part.
const CLOSED: u32 = 0o750;

impl<F: Files, T: Talk> Job<'_, F, T> {
    pub(super) fn rights_item(&mut self, item: &Item, change: &Rights) -> Done<()> {
        let Some((from, name, facts)) = self.source(item)? else { return Ok(()) };
        if matches!(facts.kind, Kind::Link | Kind::Special) {
            self.leave(&item.path, None, Why::Special);
            return Ok(());
        }
        self.change_rights(&from, &name, &facts, change, 0)
    }

    fn change_rights(
        &mut self,
        from: &At<F>,
        name: &str,
        facts: &Facts,
        change: &Rights,
        depth: usize,
    ) -> Done<()> {
        self.listen()?;
        let path = from.path_of(name);
        self.pace.at(&path);
        if !self.is_trusted(facts) {
            self.leave(&path, None, Why::Changed);
            return Ok(());
        }
        // From the inside out: a folder may be closed to who changes it by
        // the change itself.
        if change.inside && facts.kind == Kind::Folder {
            self.change_inside(from, name, facts, change, depth)?;
        }
        if change.closes && facts.kind == Kind::Folder {
            self.close_inside(from, name, facts, depth)?;
        }
        let lists = self.tried(&path, None, |files| files.lists(&from.folder, name))?;
        let Some(lists) = lists else { return Ok(()) };
        let owner = facts.owner.0;
        let change = if depth == 0 { Cow::Borrowed(change) } else { but_for(owner, change) };
        let rights = changed(facts, &lists, &change);
        if has(facts, &lists, &rights) {
            self.count();
            return Ok(());
        }
        self.set_rights(from, name, facts, lists, &rights)
    }

    fn change_inside(
        &mut self,
        from: &At<F>,
        name: &str,
        facts: &Facts,
        change: &Rights,
        depth: usize,
    ) -> Done<()> {
        let path = from.path_of(name);
        if depth >= DEPTH_MAX {
            self.leave(&path, None, Why::TooDeep);
            return Ok(());
        }
        let Some((inner, _)) = self.enter(from, name, Some(facts.id()))? else { return Ok(()) };
        let inner = Arc::new(inner);
        let names = self.tried(&path, None, |files| files.names(&inner.folder))?;
        for name in names.unwrap_or_default() {
            let path = inner.path_of(&name);
            if let Some(keeper) = self.closed(&path) {
                self.leave(&path, None, Why::Kept(keeper));
                continue;
            }
            let facts = self.tried(&path, None, |files| files.facts(&inner.folder, &name))?;
            let Some(Some(facts)) = facts else { continue };
            // A link has no rights of its own, and what another drive has
            // there is not inside of this folder.
            let ours = facts.id().0 == inner.id.0;
            if ours && matches!(facts.kind, Kind::File | Kind::Folder) {
                self.change_rights(&inner, &name, &facts, change, depth + 1)?;
            }
        }
        Ok(())
    }

    /// Takes what everybody may do from all that lies in the folder `name`,
    /// but not from what is deeper in there, where nobody comes then.
    fn close_inside(&mut self, from: &At<F>, name: &str, facts: &Facts, depth: usize) -> Done<()> {
        let path = from.path_of(name);
        let Some((inner, _)) = self.enter(from, name, Some(facts.id()))? else { return Ok(()) };
        let inner = Arc::new(inner);
        let nothing = Rights { may: vec![(Whom::Others, May::Nothing)], ..Rights::default() };
        let names = self.tried(&path, None, |files| files.names(&inner.folder))?;
        for name in names.unwrap_or_default() {
            let path = inner.path_of(&name);
            let facts = self.tried(&path, None, |files| files.facts(&inner.folder, &name))?;
            let Some(Some(facts)) = facts else { continue };
            let is_open = matches!(facts.kind, Kind::File | Kind::Folder) && facts.mode & 7 != 0;
            if is_open && facts.id().0 == inner.id.0 {
                self.change_rights(&inner, &name, &facts, &nothing, depth + 1)?;
            }
        }
        Ok(())
    }

    /// Has `name` have `rights`, and notes those it had, with the `lists`.
    pub(super) fn set_rights(
        &mut self,
        from: &At<F>,
        name: &str,
        facts: &Facts,
        lists: Lists,
        rights: &NewRights,
    ) -> Done<()> {
        let path = from.path_of(name);
        let id = facts.id();
        self.will_change(from);
        let set =
            self.tried(&path, None, |files| files.set_rights(&from.folder, name, id, rights))?;
        if set.is_none() {
            return Ok(());
        }
        self.touched.insert(id);
        if let Ok(Some(now)) = self.files.facts(&from.folder, name) {
            self.note(rights_step(path, &Facts { seen: now.seen, ..*facts }, lists));
        }
        self.count();
        Ok(())
    }
}

/// What `change` is for a file inside of the folder that it was made for,
/// when the file is `owner`'s: they have what a list says of its owner,
/// whatever it says of them by name. So their own files stay as they are in a
/// folder that they are let into or taken out of, and nobody is told that
/// only they may change them (ADR 1264).
fn but_for(owner: u32, change: &Rights) -> Cow<'_, Rights> {
    let theirs = |whom: &Whom| *whom == Whom::Person(owner);
    let named = change.may.iter().any(|(whom, _)| theirs(whom)) || change.out.iter().any(theirs);
    if !named || change.owner.is_some_and(|next| next != owner) {
        return Cow::Borrowed(change);
    }
    let mut change = change.clone();
    change.may.retain(|(whom, _)| !theirs(whom));
    change.out.retain(|whom| !theirs(whom));
    Cow::Owned(change)
}

/// Whether a file has `rights` as it is.
fn has(facts: &Facts, lists: &Lists, rights: &NewRights) -> bool {
    rights.owner.is_none_or(|owner| owner == facts.owner.0)
        && rights.group.is_none_or(|group| group == facts.owner.1)
        && rights.mode == facts.mode & 0o7777
        && rights.lists == *lists
}

/// The rights that `change` makes of those a file has.
fn changed(facts: &Facts, lists: &Lists, change: &Rights) -> NewRights {
    let folder = facts.kind == Kind::Folder;
    let own = lists.access.as_deref().and_then(Acl::from_value);
    let own = own.unwrap_or_else(|| Acl::from_mode(facts.mode));
    let runs = change.run.unwrap_or(facts.mode & 0o111 != 0);
    let access = changed_list(own, change, folder, runs);
    let mut high = change.mode.unwrap_or(facts.mode) & 0o7000;
    let given = change.owner.is_some_and(|owner| owner != facts.owner.0)
        || change.group.is_some_and(|group| group != facts.owner.1);
    if given && change.mode.is_none() && !folder {
        // A program that ran as its old owner is not to run as the new one.
        high &= !AS_OWNER;
    }
    // What is made in a folder later is as all that is in it now, if the
    // person asked for that.
    let inherited = lists.inherited.as_deref().and_then(Acl::from_value);
    let inherited = if change.inside && folder && names_people(change) {
        let list = inherited.unwrap_or_else(|| access.base());
        let change = Rights { mode: None, ..change.clone() };
        let owner = change.owner.unwrap_or(facts.owner.0);
        handed_on(changed_list(list, &change, true, true), owner).map(|list| list.to_value())
    } else if change.closes && folder {
        let mut list = inherited.unwrap_or_else(|| Acl::from_mode(CLOSED));
        list.set(Entry { tag: Tag::Other, id: NO_ID, perm: 0 });
        Some(list.to_value())
    } else {
        lists.inherited.clone()
    };
    NewRights {
        owner: change.owner,
        group: change.group,
        mode: high | mode_of(&access),
        lists: Lists { access: (!access.is_base()).then(|| access.to_value()), inherited },
    }
}

/// The list for what is made in a folder of `owner`'s that has `list` for it
/// now: none once it is for nobody but them. While it is for others the
/// owner is named in it, so that what those put there is the owner's to use
/// too.
fn handed_on(mut list: Acl, owner: u32) -> Option<Acl> {
    list.remove(Tag::User, owner);
    if !list.has_named() {
        return None;
    }
    list.set(Entry { tag: Tag::User, id: owner, perm: 7 });
    list.set(Entry { tag: Tag::Mask, id: NO_ID, perm: list.calc_mask() });
    Some(list)
}

/// Whether `change` is about people or groups that only an access list
/// names.
fn names_people(change: &Rights) -> bool {
    let named = |whom: &Whom| matches!(whom, Whom::Person(_) | Whom::People(_));
    change.may.iter().any(|(whom, _)| named(whom)) || change.out.iter().any(named)
}

fn changed_list(mut list: Acl, change: &Rights, folder: bool, runs: bool) -> Acl {
    let entry = |tag, id, perm| Entry { tag, id, perm };
    if let Some(mode) = change.mode {
        // As chmod does it: with an access list the middle three bits are
        // what everybody named in it can have at most.
        let limit = if list.mask().is_some() { Tag::Mask } else { Tag::GroupObj };
        for (tag, shift) in [(Tag::UserObj, 6), (limit, 3), (Tag::Other, 0)] {
            list.set(entry(tag, NO_ID, ((mode >> shift) & 7) as u8));
        }
    }
    for &whom in &change.out {
        let (tag, id) = tag_of(whom);
        if tag.named() {
            list.remove(tag, id);
        }
    }
    for &(whom, may) in &change.may {
        let (tag, id) = tag_of(whom);
        let perm = match may {
            May::Nothing => 0,
            May::Pass => u8::from(folder),
            May::Read => 4 | u8::from(folder || runs),
            May::Change => 6 | u8::from(folder || runs),
        };
        list.set(entry(tag, id, perm));
    }
    if let (Some(run), false) = (change.run, folder) {
        for entry in &mut list.entries {
            let reads = entry.perm & 4 != 0;
            entry.perm = entry.perm & 6 | u8::from(run && reads);
        }
    }
    if !list.has_named() {
        // What the mask kept from the group stays so.
        if let (Some(mask), Some(&group)) = (list.mask(), list.get(Tag::GroupObj, NO_ID)) {
            let perm = if change.may.iter().any(|(whom, _)| *whom == Whom::Group) {
                group.perm
            } else {
                group.perm & mask
            };
            list.set(Entry { perm, ..group });
            list.remove(Tag::Mask, NO_ID);
        }
    } else if change.may.iter().any(|(whom, _)| tag_of(*whom).0.masked()) || list.mask().is_none() {
        list.set(entry(Tag::Mask, NO_ID, list.calc_mask()));
    }
    list
}

fn tag_of(whom: Whom) -> (Tag, u32) {
    match whom {
        Whom::Owner => (Tag::UserObj, NO_ID),
        Whom::Group => (Tag::GroupObj, NO_ID),
        Whom::Others => (Tag::Other, NO_ID),
        Whom::Person(id) => (Tag::User, id),
        Whom::People(id) => (Tag::Group, id),
    }
}

/// The nine bits of the mode that goes with `list`.
pub(super) fn mode_of(list: &Acl) -> u32 {
    let perm = |tag| list.get(tag, NO_ID).map_or(0, |entry| u32::from(entry.perm));
    let group = list.mask().map_or_else(|| perm(Tag::GroupObj), u32::from);
    perm(Tag::UserObj) << 6 | group << 3 | perm(Tag::Other)
}

#[cfg(test)]
mod tests {
    use acl::{Acl, NO_ID, Tag};
    use file_work::plan::{May, Moment, Rights, Seen, Whom};

    use super::{but_for, changed, has};
    use crate::files::{Facts, Kind, Lists, NewRights};

    fn facts(kind: Kind, mode: u32) -> Facts {
        let none = Moment::default();
        let folder = kind == Kind::Folder;
        let seen = Seen { dev: 1, ino: 1, folder, size: 0, modified: none, changed: none };
        Facts { seen, kind, links: 1, held: 0, mode, owner: (1000, 1000), accessed: none }
    }

    fn list(rights: &NewRights) -> Acl {
        Acl::from_value(rights.lists.access.as_ref().unwrap()).unwrap()
    }

    #[test]
    fn a_person_gets_a_place_in_the_list_and_leaves_it() {
        let file = facts(Kind::File, 0o640);
        let dana = Rights { may: vec![(Whom::Person(1001), May::Change)], ..Rights::default() };
        let given = changed(&file, &Lists::default(), &dana);
        // The group's bits are what those named can have at most.
        assert_eq!(given.mode, 0o660);
        let entry = |tag, id| list(&given).get(tag, id).map(|entry| entry.perm);
        assert_eq!(entry(Tag::User, 1001), Some(6));
        assert_eq!(entry(Tag::GroupObj, NO_ID), Some(4), "the group still only reads");
        let out = Rights { out: vec![Whom::Person(1001)], ..Rights::default() };
        let taken = changed(&facts(Kind::File, 0o660), &given.lists, &out);
        assert_eq!((taken.mode, taken.lists), (0o640, Lists::default()));
    }

    #[test]
    fn what_others_put_into_a_folder_of_mine_is_mine_to_use_too() {
        let share = |may| Rights { may, inside: true, ..Rights::default() };
        let folder = facts(Kind::Folder, 0o700);
        let dana = share(vec![(Whom::Person(1001), May::Change)]);
        let given = changed(&folder, &Lists::default(), &dana);
        let inherited = Acl::from_value(given.lists.inherited.as_ref().unwrap()).unwrap();
        for person in [1000, 1001] {
            assert_eq!(inherited.get(Tag::User, person).map(|entry| entry.perm), Some(7));
        }
        assert!(list(&given).get(Tag::User, 1000).is_none(), "the owner has the folder anyway");
        let out = Rights { out: vec![Whom::Person(1001)], ..share(Vec::new()) };
        let taken = changed(&facts(Kind::Folder, given.mode), &given.lists, &out);
        assert_eq!((taken.mode, taken.lists), (0o700, Lists::default()));
    }

    #[test]
    fn a_file_stays_as_it_is_for_a_change_about_its_owner_alone() {
        let (mine, theirs) = (1000, 1001);
        let share = Rights { may: vec![(Whom::Person(theirs), May::Read)], ..Rights::default() };
        let given = changed(&facts(Kind::File, 0o600), &Lists::default(), &share);
        let file = Facts { owner: (theirs, theirs), ..facts(Kind::File, given.mode) };
        let out = Rights { out: vec![Whom::Person(theirs)], ..Rights::default() };
        let after = |owner, change| changed(&file, &given.lists, &but_for(owner, change));
        assert!(has(&file, &given.lists, &after(theirs, &out)));
        assert!(!has(&file, &given.lists, &after(mine, &out)));
        // Who gives it away is somebody that the list names from then on.
        let away = Rights { owner: Some(mine), ..out.clone() };
        assert_eq!(*but_for(theirs, &away), away);
        let both = Rights { mode: Some(0o600), ..out };
        assert_eq!(but_for(theirs, &both).mode, Some(0o600), "what is about all goes on");
    }

    #[test]
    fn who_only_goes_through_a_folder_sees_nothing_in_it() {
        let dana = Rights { may: vec![(Whom::Person(1001), May::Pass)], ..Rights::default() };
        for (kind, perm) in [(Kind::Folder, 1), (Kind::File, 0)] {
            let given = changed(&facts(kind, 0o700), &Lists::default(), &dana);
            let entry = list(&given).get(Tag::User, 1001).map(|entry| entry.perm);
            assert_eq!(entry, Some(perm));
        }
    }

    #[test]
    fn the_mask_keeps_what_it_kept_when_the_last_name_goes() {
        let dana = Rights { may: vec![(Whom::Person(1001), May::Read)], ..Rights::default() };
        let given = changed(&facts(Kind::File, 0o664), &Lists::default(), &dana);
        let closed = Rights { mode: Some(0o600), ..Rights::default() };
        let closed = changed(&facts(Kind::File, given.mode), &given.lists, &closed);
        assert_eq!(closed.mode, 0o600);
        assert_eq!(list(&closed).get(Tag::GroupObj, NO_ID).unwrap().perm, 6);
        let out = Rights { out: vec![Whom::Person(1001)], ..Rights::default() };
        assert_eq!(changed(&facts(Kind::File, 0o600), &closed.lists, &out).mode, 0o600);
    }

    #[test]
    fn a_program_runs_for_all_who_read_it_and_a_folder_opens() {
        let run = Rights { run: Some(true), ..Rights::default() };
        assert_eq!(changed(&facts(Kind::File, 0o640), &Lists::default(), &run).mode, 0o750);
        let stop = Rights { run: Some(false), ..Rights::default() };
        assert_eq!(changed(&facts(Kind::File, 0o755), &Lists::default(), &stop).mode, 0o644);
        assert_eq!(changed(&facts(Kind::Folder, 0o755), &Lists::default(), &stop).mode, 0o755);
        let all = Rights { may: vec![(Whom::Others, May::Read)], ..Rights::default() };
        assert_eq!(changed(&facts(Kind::Folder, 0o700), &Lists::default(), &all).mode, 0o705);
        assert_eq!(changed(&facts(Kind::File, 0o600), &Lists::default(), &all).mode, 0o604);
        assert_eq!(changed(&facts(Kind::File, 0o700), &Lists::default(), &all).mode, 0o705);
    }

    #[test]
    fn what_ran_as_its_owner_does_not_run_as_the_next() {
        let give = Rights { owner: Some(0), ..Rights::default() };
        assert_eq!(changed(&facts(Kind::File, 0o6755), &Lists::default(), &give).mode, 0o755);
        let same = Rights { owner: Some(1000), ..Rights::default() };
        assert_eq!(changed(&facts(Kind::File, 0o4755), &Lists::default(), &same).mode, 0o4755);
        // A folder's bit only says which group new files get.
        assert_eq!(changed(&facts(Kind::Folder, 0o2755), &Lists::default(), &give).mode, 0o2755);
    }

    #[test]
    fn everything_inside_means_what_comes_later_too() {
        let may = vec![(Whom::People(50), May::Change)];
        let inside = Rights { may, inside: true, ..Rights::default() };
        let folder = changed(&facts(Kind::Folder, 0o750), &Lists::default(), &inside);
        let later = Acl::from_value(folder.lists.inherited.as_ref().unwrap()).unwrap();
        assert_eq!(later.get(Tag::Group, 50).unwrap().perm, 7);
        assert_eq!(later.missing(), None);
        let file = changed(&facts(Kind::File, 0o640), &Lists::default(), &inside);
        assert_eq!(file.lists.inherited, None);
        assert_eq!(list(&file).get(Tag::Group, 50).unwrap().perm, 6);
    }
}
