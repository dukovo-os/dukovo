// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The accounts of this computer, as far as a window says them: what people
//! and groups are called, who is in a group, and who can be added to an
//! access list. The files of the accounts are only read; where a name is
//! missing, its number shows in its place.

use std::fs;
use std::path::Path;

use accounts::{Group, User};
use file_work::plan::Whom;

/// The users and groups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct People {
    /// The accounts of this computer.
    users: Vec<User>,
    /// Its groups.
    groups: Vec<Group>,
}

impl People {
    /// Reads the accounts from the files `passwd` and `group`. What cannot be
    /// read is as if it were not there.
    #[must_use]
    pub fn read(passwd: &Path, group: &Path) -> People {
        let text = |path| fs::read_to_string(path).unwrap_or_default();
        People::parse(&text(passwd), &text(group))
    }

    /// The people and groups that the two files name.
    fn parse(passwd: &str, group: &str) -> People {
        People {
            users: passwd.lines().filter_map(User::parse).collect(),
            groups: group.lines().filter_map(Group::parse).collect(),
        }
    }

    /// The account with the number `uid`.
    fn user(&self, uid: u32) -> Option<&User> {
        self.users.iter().find(|user| user.uid == uid)
    }

    /// The group with the number `gid`.
    fn group(&self, gid: u32) -> Option<&Group> {
        self.groups.iter().find(|group| group.gid == gid)
    }

    /// What the person with the number `uid` is called: their full name, or
    /// the name they sign in with.
    #[must_use]
    pub fn person(&self, uid: u32) -> String {
        let Some(user) = self.user(uid) else { return uid.to_string() };
        // The full name is the first field of the comment; the rest is a
        // room and telephone numbers.
        let full = user.full_name.split(',').next().unwrap_or_default().trim();
        if full.is_empty() { user.name.clone() } else { full.to_owned() }
    }

    /// The name that the person with the number `uid` signs in with.
    #[must_use]
    pub fn login(&self, uid: u32) -> String {
        self.user(uid).map_or_else(|| uid.to_string(), |user| user.name.clone())
    }

    /// The name of the group with the number `gid`.
    #[must_use]
    pub fn group_name(&self, gid: u32) -> String {
        self.group(gid).map_or_else(|| gid.to_string(), |group| group.name.clone())
    }

    /// How many people have an account here. The guest is one of them while
    /// they are signed in.
    #[must_use]
    pub fn persons(&self) -> usize {
        self.users.iter().filter(|user| user.is_person()).count()
    }

    /// The numbers of all of them but `uid`.
    pub fn others(&self, uid: u32) -> impl Iterator<Item = u32> {
        let persons = self.users.iter().filter(|user| user.is_person());
        persons.map(|user| user.uid).filter(move |&other| other != uid)
    }

    /// The numbers of the people in the group `gid`, whose own group it is
    /// or who are listed in it.
    #[must_use]
    pub fn members(&self, gid: u32) -> Vec<u32> {
        let group = self.group(gid);
        let in_it = |user: &&User| {
            user.gid == gid || group.is_some_and(|group| accounts::is_member(user, group))
        };
        self.users.iter().filter(in_it).map(|user| user.uid).collect()
    }

    /// How many are in the group `gid`.
    #[must_use]
    pub fn count(&self, gid: u32) -> usize {
        self.members(gid).len()
    }

    /// Whether the group `gid` is nobody but the person `uid`.
    #[must_use]
    pub fn is_private(&self, gid: u32, uid: u32) -> bool {
        self.members(gid).iter().all(|&member| member == uid)
    }

    /// The groups that the person `uid` is in.
    #[must_use]
    pub fn groups_of(&self, uid: u32) -> Vec<u32> {
        let Some(user) = self.user(uid) else { return Vec::new() };
        let listed = self.groups.iter().filter(|group| accounts::is_member(user, group));
        std::iter::once(user.gid).chain(listed.map(|group| group.gid)).collect()
    }

    /// Who can be added to the list of a file that `listed` are in already:
    /// the other people, and the groups of more than one.
    #[must_use]
    pub fn to_add(&self, listed: &[Whom]) -> Vec<Whom> {
        let people = self.users.iter().filter(|user| user.is_person());
        let groups = self.groups.iter().filter(|group| self.count(group.gid) > 1);
        let all = people
            .map(|user| Whom::Person(user.uid))
            .chain(groups.map(|group| Whom::People(group.gid)));
        all.filter(|whom| !listed.contains(whom)).collect()
    }
}

#[cfg(test)]
mod tests {
    use file_work::plan::Whom;

    use super::People;

    /// Three people, of whom two are in the group family.
    fn household() -> People {
        let passwd = "root:x:0:0:System:/users/root:/s\n\
                      alex:x:1000:1000::/users/alex:/s\n\
                      dana:x:1001:1001:Dana,,,:/users/dana:/s\n\
                      kim:x:1002:1002:Kim:/users/kim:/s\n";
        let group = "alex:x:1000:\ndana:x:1001:\nfamily:x:50:alex,dana\n";
        People::parse(passwd, group)
    }

    #[test]
    fn people_and_groups_are_called_by_their_names() {
        let people = household();
        assert_eq!(people.person(1000), "alex");
        assert_eq!(people.person(1001), "Dana");
        assert_eq!(people.person(4000), "4000");
        assert_eq!(people.group_name(50), "family");
        assert_eq!(people.persons(), 3);
        assert_eq!(people.count(50), 2);
        assert!(people.is_private(1000, 1000));
        assert!(!people.is_private(50, 1000));
        assert_eq!(people.groups_of(1001), [1001, 50]);
    }

    #[test]
    fn who_is_listed_already_cannot_be_added() {
        let listed = [Whom::Person(1001)];
        let to_add = household().to_add(&listed);
        assert_eq!(to_add, [Whom::Person(1000), Whom::Person(1002), Whom::People(50)]);
    }
}
