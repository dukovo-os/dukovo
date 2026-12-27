// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who may use files and folders, as a list of them says it: the owner, the
//! people and groups of the access list, the file's own group and everyone
//! else, each with what they may do, and the nine bits of the detailed
//! rights. It only reads the disk; the changes it leads to are docd's.

use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use acl::{Acl, Entry, NO_ID, Tag};
use file_work::plan::{May, Moment, Rights, Seen, Whom};

/// The permission bit that lets somebody read, and look into a folder.
const READ: u8 = 4;
/// The permission bit that lets somebody change.
const WRITE: u8 = 2;
/// The permission bit that lets somebody run, and go into a folder.
const RUN: u8 = 1;

/// The rights of one file or folder, as the disk has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owned {
    /// The number of its owner.
    pub uid: u32,
    /// The number of its group.
    pub gid: u32,
    /// All twelve bits of its mode.
    pub mode: u32,
    /// Its access list, or the one its mode says.
    pub acl: Acl,
    /// Whether it is a folder.
    pub folder: bool,
}

impl Owned {
    /// The rights of what is at `path`, of which `meta` was read, and not of
    /// what a link there leads to.
    #[must_use]
    pub fn read(path: &Path, meta: &Metadata) -> Owned {
        Owned {
            uid: meta.uid(),
            gid: meta.gid(),
            mode: meta.mode() & 0o7777,
            // A link has no list, and a drive that keeps none has its mode.
            acl: acl::access_list(path, meta.mode(), true)
                .unwrap_or_else(|_| Acl::from_mode(meta.mode())),
            folder: meta.is_dir(),
        }
    }

    /// What the entry of `whom` gives them, after the mask: read 4, write 2,
    /// run 1. Somebody without an entry has what everyone else has.
    fn perm(&self, whom: Whom) -> u8 {
        let masked = self.acl.mask().unwrap_or(7);
        let entry = |tag, id| self.acl.get(tag, id).map(|entry| entry.perm & masked);
        let of_mode = |shift: u32| ((self.mode >> shift) & 7) as u8;
        match whom {
            Whom::Owner => of_mode(6),
            Whom::Group => entry(Tag::GroupObj, NO_ID).unwrap_or_else(|| of_mode(3)),
            Whom::Others => of_mode(0),
            Whom::Person(id) => entry(Tag::User, id).unwrap_or_else(|| of_mode(0)),
            Whom::People(id) => entry(Tag::Group, id).unwrap_or_else(|| of_mode(0)),
        }
    }

    /// Whether the access list names a person or a group.
    #[must_use]
    pub fn is_shared(&self) -> bool {
        self.acl.has_named()
    }

    /// What the person with the number `uid`, who is in `groups`, may do.
    #[must_use]
    pub fn may(&self, uid: u32, groups: &[u32]) -> May {
        self.level(self.perm_of(uid, groups))
    }

    /// Whether that person comes through the folder to what is in it.
    #[must_use]
    pub fn lets_through(&self, uid: u32, groups: &[u32]) -> bool {
        self.perm_of(uid, groups) & RUN != 0
    }

    /// What `whom` may do by an entry of their own in the access list, if
    /// there is one.
    #[must_use]
    pub fn named(&self, whom: Whom) -> Option<May> {
        let (tag, id) = entry_of(whom)?;
        self.acl.get(tag, id).map(|_| self.level(self.perm(whom)))
    }

    /// Leaves nothing for everybody, as the folder that it is in does once
    /// it closes what is in it ([`file_work::plan::Rights::closes`]).
    pub fn close(&mut self) {
        self.mode &= !7;
        self.acl.set(Entry { tag: Tag::Other, id: NO_ID, perm: 0 });
    }

    /// Has the access list no longer name `whom`, but for what that does to
    /// others.
    pub fn forget(&mut self, whom: Whom) {
        if let Some((tag, id)) = entry_of(whom) {
            self.acl.remove(tag, id);
        }
    }

    /// The rights of that person: read 4, write 2, run 1.
    fn perm_of(&self, uid: u32, groups: &[u32]) -> u8 {
        if uid == self.uid {
            return self.perm(Whom::Owner);
        }
        let named = |tag, id| self.acl.get(tag, id).is_some();
        if named(Tag::User, uid) {
            return self.perm(Whom::Person(uid));
        }
        let own = groups.contains(&self.gid).then(|| self.perm(Whom::Group));
        let of_list = groups.iter().filter(|&&gid| named(Tag::Group, gid));
        let of_list = of_list.map(|&gid| self.perm(Whom::People(gid)));
        let by_groups = own.into_iter().chain(of_list).reduce(|all, one| all | one);
        by_groups.unwrap_or_else(|| self.perm(Whom::Others))
    }

    /// What the permission bits `perm` let somebody do with it.
    fn level(&self, perm: u8) -> May {
        if perm & WRITE != 0 {
            May::Change
        } else if perm & READ != 0 {
            May::Read
        } else if perm & RUN != 0 && self.folder {
            May::Pass
        } else {
            May::Nothing
        }
    }
}

/// What tells the file or folder that `meta` was read of from another one
/// with its name, for docd.
#[must_use]
pub fn seen(meta: &Metadata) -> Seen {
    let moment = |seconds, nanoseconds| Moment(seconds, u32::try_from(nanoseconds).unwrap_or(0));
    Seen {
        dev: meta.dev(),
        ino: meta.ino(),
        folder: meta.is_dir(),
        size: if meta.is_file() { meta.len() } else { 0 },
        modified: moment(meta.mtime(), meta.mtime_nsec()),
        changed: moment(meta.ctime(), meta.ctime_nsec()),
    }
}

/// Where an access list has an entry of its own for `whom`, if it can.
fn entry_of(whom: Whom) -> Option<(Tag, u32)> {
    match whom {
        Whom::Person(uid) => Some((Tag::User, uid)),
        Whom::People(gid) => Some((Tag::Group, gid)),
        Whom::Owner | Whom::Group | Whom::Others => None,
    }
}

/// One line of the list: somebody and what they may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// Who.
    pub whom: Whom,
    /// What they may do, or none where the files differ.
    pub level: Option<May>,
}

/// What all of `items` say of `whom`, if they agree.
fn shared_level(items: &[Owned], whom: Whom) -> Option<May> {
    let mut levels = items.iter().map(|item| item.level(item.perm(whom)));
    let first = levels.next()?;
    levels.all(|other| other == first).then_some(first)
}

/// The lines of the list for `items`: the owner, the people and the groups
/// that an access list names, the group of the files if `is_private` does
/// not say that it is the owner's alone, and everyone else.
#[must_use]
pub fn lines(items: &[Owned], is_private: impl Fn(u32, u32) -> bool) -> Vec<Line> {
    let mut people = Vec::new();
    let mut groups = Vec::new();
    let entries =
        items.iter().flat_map(|item| item.acl.entries.iter().map(move |entry| (item, entry)));
    for (item, entry) in entries {
        match entry.tag {
            // What a list says of the owner themselves is never looked at.
            Tag::User if entry.id == item.uid => {}
            Tag::User => people.push(entry.id),
            Tag::Group => groups.push(entry.id),
            _ => {}
        }
    }
    for numbers in [&mut people, &mut groups] {
        numbers.sort_unstable();
        numbers.dedup();
    }
    // The group of the files has a line where it is one group for all of
    // them and means more people than the owner.
    let own_group = items.first().map(|first| (first.gid, first.uid));
    let own_group = own_group
        .filter(|&(gid, uid)| items.iter().all(|item| item.gid == gid) && !is_private(gid, uid));
    let whoms = std::iter::once(Whom::Owner)
        .chain(people.into_iter().map(Whom::Person))
        .chain(groups.into_iter().map(Whom::People))
        .chain(own_group.map(|_| Whom::Group))
        .chain([Whom::Others]);
    whoms.map(|whom| Line { whom, level: shared_level(items, whom) }).collect()
}

/// Whether all of `items` can be run by somebody.
#[must_use]
pub fn all_run(items: &[Owned]) -> bool {
    !items.is_empty() && items.iter().all(|item| item.mode & 0o111 != 0)
}

/// One bit of the nine of the detailed rights: which class, and which right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bit {
    /// 0 the owner, 1 the group, 2 everyone else.
    pub class: u32,
    /// 0 read, 1 write, 2 run.
    pub right: u32,
}

impl Bit {
    /// All nine, row by row.
    pub fn all() -> impl Iterator<Item = Bit> {
        (0..3).flat_map(|class| (0..3).map(move |right| Bit { class, right }))
    }

    /// The bit of this right in a mode.
    fn mask(self) -> u32 {
        u32::from([READ, WRITE, RUN][self.right as usize % 3]) << (6 - 3 * (self.class % 3))
    }

    /// Whether `mode` has it.
    #[must_use]
    pub fn is_in(self, mode: u32) -> bool {
        mode & self.mask() != 0
    }

    /// `mode` with it, or without it.
    #[must_use]
    pub fn set(self, mode: u32, on: bool) -> u32 {
        if on { mode | self.mask() } else { mode & !self.mask() }
    }

    /// Its number among the nine.
    #[must_use]
    pub fn number(self) -> u64 {
        u64::from(self.class * 3 + self.right)
    }

    /// The bit with the number `number`.
    #[must_use]
    pub fn numbered(number: u64) -> Option<Bit> {
        Bit::all().find(|bit| bit.number() == number)
    }
}

/// The letters of `mode`: "rw-r-----".
#[must_use]
pub fn letters(mode: u32) -> String {
    let letter =
        |bit: Bit| if bit.is_in(mode) { ['r', 'w', 'x'][bit.right as usize % 3] } else { '-' };
    Bit::all().map(letter).collect()
}

/// The number of `mode`, as chmod takes it: "640".
#[must_use]
pub fn number(mode: u32) -> String {
    let mode = mode & 0o7777;
    if mode > 0o777 { format!("{mode:04o}") } else { format!("{mode:03o}") }
}

/// The change that gives `whom` what `may` says.
#[must_use]
pub fn give(whom: Whom, may: May, inside: bool) -> Rights {
    Rights { may: vec![(whom, may)], inside, ..Rights::default() }
}

/// The change that has everything in a folder be as `lines` say the folder
/// is. A line on which the files differ changes nothing.
#[must_use]
pub fn everything_inside(lines: &[Line]) -> Rights {
    let may = lines.iter().filter_map(|line| Some((line.whom, line.level?))).collect();
    Rights { may, inside: true, ..Rights::default() }
}

#[cfg(test)]
mod tests {
    use acl::{Acl, Entry, NO_ID, Tag};
    use file_work::plan::{May, Whom};

    use super::{Bit, Line, Owned, everything_inside, letters, lines, number};

    fn owned(mode: u32, named: &[(Tag, u32, u8)]) -> Owned {
        let mut acl = Acl::from_mode(mode);
        for &(tag, id, perm) in named {
            acl.set(Entry { tag, id, perm });
        }
        if acl.has_named() {
            acl.set(Entry { tag: Tag::Mask, id: NO_ID, perm: ((mode >> 3) & 7) as u8 });
        }
        Owned { uid: 1000, gid: 1000, mode, acl, folder: false }
    }

    fn line(whom: Whom, may: Option<May>) -> Line {
        Line { whom, level: may }
    }

    #[test]
    fn a_folder_that_lets_somebody_through_shows_them_nothing() {
        let file = owned(0o711, &[(Tag::User, 1001, 1)]);
        let folder = Owned { folder: true, ..file.clone() };
        for uid in [1001, 1002] {
            assert_eq!(file.may(uid, &[]), May::Nothing);
            assert_eq!(folder.may(uid, &[]), May::Pass);
            assert!(folder.lets_through(uid, &[]));
        }
        assert_eq!(folder.named(Whom::Person(1001)), Some(May::Pass));
        assert_eq!(folder.named(Whom::Person(1002)), None);
        assert!(!owned(0o640, &[]).lets_through(1002, &[1000]));
    }

    #[test]
    fn the_list_has_the_owner_the_named_the_group_and_everyone_else() {
        let file = owned(0o640, &[(Tag::User, 1001, 4), (Tag::Group, 50, 6)]);
        let all = lines(std::slice::from_ref(&file), |_, _| false);
        let expected = [
            line(Whom::Owner, Some(May::Change)),
            line(Whom::Person(1001), Some(May::Read)),
            // The mask keeps the group from writing.
            line(Whom::People(50), Some(May::Read)),
            line(Whom::Group, Some(May::Read)),
            line(Whom::Others, Some(May::Nothing)),
        ];
        assert_eq!(all, expected);
        let private = lines(&[file], |gid, _| gid == 1000);
        assert!(!private.iter().any(|line| line.whom == Whom::Group), "{private:?}");
    }

    #[test]
    fn files_that_differ_are_mixed() {
        let both = [owned(0o644, &[]), owned(0o600, &[])];
        let all = lines(&both, |_, _| true);
        assert_eq!(all, [line(Whom::Owner, Some(May::Change)), line(Whom::Others, None)]);
        let inside = everything_inside(&all);
        assert_eq!(inside.may, [(Whom::Owner, May::Change)]);
        assert!(inside.inside);
    }

    #[test]
    fn what_somebody_may_do_comes_from_the_first_entry_that_is_theirs() {
        let file = owned(0o664, &[(Tag::User, 1001, 0), (Tag::Group, 50, 6)]);
        assert_eq!(file.may(1000, &[]), May::Change);
        assert_eq!(file.may(1001, &[50]), May::Nothing, "their own entry counts, not the group's");
        assert_eq!(file.may(1002, &[50]), May::Change);
        assert_eq!(file.may(1002, &[1000]), May::Change, "the file's group");
        assert_eq!(file.may(1002, &[7]), May::Read, "as everyone else");
    }

    #[test]
    fn the_detailed_rights_are_the_nine_bits() {
        assert_eq!(letters(0o640), "rw-r-----");
        assert_eq!(number(0o640), "640");
        assert_eq!(number(0o2755), "2755");
        let run = Bit { class: 2, right: 2 };
        assert_eq!(run.set(0o640, true), 0o641);
        assert_eq!(run.set(0o641, false), 0o640);
        assert_eq!(Bit::numbered(run.number()), Some(run));
        assert_eq!(Bit::all().count(), 9);
    }
}
