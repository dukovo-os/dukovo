// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The groups people make (ADR 1114), which group(8) makes, renames and
//! removes and whose members it sets, through authd(8).
//!
//! A group in [`GROUP`](crate::GROUP) is one of three [`Kind`]s. A custom
//! group has a number from the range of people's accounts, the same pool
//! of numbers as theirs ([`free_number`]), and is no account's own group:
//! group(8) changes those alone. An account's own group comes and goes
//! with the account. The system's groups, root's, [`ADMINS`],
//! [`WITHOUT_PASSWORD`], [`CONSOLE`], [`EVERYONE`], services' own and their sockets'
//! (ADR 0477), are changed by `user set` or by what installs an app.
//!
//! A custom group's members are people's accounts, managed ones among
//! them: a service is given its groups by its service file, never by the
//! group file. A session takes at most `GROUPS_MAX` groups besides its
//! own (32, radix-names(2)), so no change puts an account in more ([`add`]
//! and [`set_members`] are given that limit), and no line grows past
//! [`LINE_MAX`], which the C library reads whole.
//!
//! The members a session has are those of the moment it started: a change
//! counts from each member's next sign-in, as on Linux.

use crate::{
    ADMINS, CONSOLE, DISPLAY, EVERYONE, FIRST_USER, Group, LAST_USER, LINE_MAX, SESSION,
    SOCKET_GROUP_SUFFIX, Table, User, WITHOUT_PASSWORD, check_name, free_number, other_groups,
    shown,
};

/// The names of groups that the system keeps, which no group people make
/// and no account takes: the system makes [`ADMINS`], [`WITHOUT_PASSWORD`],
/// [`CONSOLE`], [`DISPLAY`] and [`EVERYONE`] when it first needs them, and would find
/// another's group in their place; [`SESSION`] is sessiond's account's
/// own; `nobody` and `nogroup` are the names other systems give the group
/// of no one.
pub const RESERVED: [&str; 9] =
    ["root", ADMINS, WITHOUT_PASSWORD, CONSOLE, DISPLAY, EVERYONE, SESSION, "nobody", "nogroup"];

/// What kind of group a group is, which says what changes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A group people make: numbered as people's accounts are, no
    /// account's own, and not a name the system keeps. group(8) changes
    /// it.
    Custom,
    /// A person's account's own group, which comes and goes with it.
    Account,
    /// The system's.
    System,
}

impl Kind {
    /// The word `group show` and its JSON give it.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Custom => "custom",
            Kind::Account => "account",
            Kind::System => "system",
        }
    }
}

/// What kind of group `group` is.
pub fn kind(group: &Group, users: &Table<User>) -> Kind {
    if owner(group, users).is_some() {
        Kind::Account
    } else if (FIRST_USER..=LAST_USER).contains(&group.gid)
        && !RESERVED.contains(&group.name.as_str())
    {
        Kind::Custom
    } else {
        Kind::System
    }
}

/// The person whose own group `group` is, if it is one's.
fn owner<'a>(group: &Group, users: &'a Table<User>) -> Option<&'a User> {
    users.entries().find(|u| u.is_person() && u.gid == group.gid)
}

/// The words of ACC-110: there is no group `name`.
pub fn no_such_group(name: &str) -> String {
    format!("there is no group called {}; `group list` shows the groups (ACC-110)", shown(name))
}

/// Why `name` cannot be a new group's name, if it cannot: it is an
/// account's name as [`check_name`] takes one, and no group or account
/// has it, and the system does not keep it (ACC-111).
pub fn check_new_name(
    name: &str,
    users: &Table<User>,
    groups: &Table<Group>,
) -> Result<(), String> {
    check_name(name)?;
    if RESERVED.contains(&name) {
        Err(format!("{name} is kept for the system's own groups: choose another name (ACC-111)"))
    } else if name.ends_with(SOCKET_GROUP_SUFFIX) {
        Err("names that end in -socket are kept for apps' socket groups: choose another name \
             (ACC-111)"
            .into())
    } else if groups.entries().any(|g| g.name == name) {
        Err(format!("there is a group called {name} already: choose another name (ACC-111)"))
    } else if users.entries().any(|u| u.name == name) {
        Err(format!(
            "there is an account called {name} already, and a group cannot have an account's \
             name (ACC-111)"
        ))
    } else {
        Ok(())
    }
}

/// The custom group `name`, or why there is none that group(8) changes
/// (ACC-110, ACC-112).
pub fn custom<'a>(
    groups: &'a Table<Group>,
    users: &Table<User>,
    name: &str,
) -> Result<&'a Group, String> {
    let group = groups.entries().find(|g| g.name == name).ok_or_else(|| no_such_group(name))?;
    match kind(group, users) {
        Kind::Custom => Ok(group),
        Kind::Account => {
            let owner = owner(group, users).map_or(name, |user| user.name.as_str());
            Err(format!(
                "{name} is the own group of the account {owner}, which goes with it: `group` \
                 changes the groups made with `group add` (ACC-112)"
            ))
        }
        Kind::System => Err(match name {
            ADMINS => "admins is a system group: `user set --admin NAME` puts an account in it \
                       (ACC-112)"
                .into(),
            CONSOLE => "console is a system group: `user set --console NAME` puts an account in \
                        it (ACC-112)"
                .into(),
            WITHOUT_PASSWORD => "elevate-without-password is a system group: `user set \
                                 --elevate-without-password NAME` puts an account in it \
                                 (ACC-112)"
                .into(),
            _ => format!("{name} is a system group, which `group` does not change (ACC-112)"),
        }),
    }
}

/// The account `name`, if it may be a member of a group people make: a
/// person's account (ACC-101, ACC-113).
pub fn check_member<'a>(users: &'a Table<User>, name: &str) -> Result<&'a User, String> {
    let user = users.entries().find(|u| u.name == name).ok_or_else(|| {
        format!(
            "there is no account called {}; `user list` shows the accounts (ACC-101)",
            shown(name)
        )
    })?;
    if user.is_service() {
        Err(format!(
            "{name} is a service's account: a service is given a group by its service file's \
             `groups` (ACC-113)"
        ))
    } else if !user.is_person() {
        Err(format!("{name} is not a person's account (ACC-113)"))
    } else {
        Ok(user)
    }
}

/// Whether `group`'s line fits in [`LINE_MAX`] bytes (ACC-113).
pub fn check_line(group: &Group) -> Result<(), String> {
    let length = group.to_string().len();
    if length <= LINE_MAX {
        return Ok(());
    }
    Err(format!(
        "the group file's line for {} would be {} bytes with its newline, and programs read {} at \
         most: give the group fewer members, or members with shorter names (ACC-113)",
        group.name,
        length + 1,
        LINE_MAX + 1
    ))
}

/// Whether each of `added`, in `groups` as they would be, is in at most
/// `max_groups` groups besides its own (ACC-113).
fn check_room(
    users: &Table<User>,
    groups: &Table<Group>,
    added: &[String],
    max_groups: usize,
) -> Result<(), String> {
    for name in added {
        let Some(user) = users.entries().find(|u| &u.name == name) else { continue };
        let count = other_groups(user, groups, usize::MAX).len();
        if count > max_groups {
            return Err(format!(
                "{name} would be in {count} groups besides their own, and a session takes \
                 {max_groups} at most (ACC-113)"
            ));
        }
    }
    Ok(())
}

/// `names` without the empty ones, each once, in their order.
fn unique(names: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for name in names {
        if !name.is_empty() && !found.contains(name) {
            found.push(name.clone());
        }
    }
    found
}

/// Adds the group `name` to `groups` with `members`, each once: the
/// lowest free number a person's account could have, not `retired`, and
/// each member in at most `max_groups` groups besides its own. Its number,
/// or why it cannot be made; `groups` is unchanged then.
pub fn add(
    users: &Table<User>,
    groups: &mut Table<Group>,
    name: &str,
    members: &[String],
    retired: &[u32],
    max_groups: usize,
) -> Result<u32, String> {
    check_new_name(name, users, groups)?;
    let members = unique(members);
    for member in &members {
        check_member(users, member)?;
    }
    let number = free_number(users, groups, retired)
        .ok_or("every number of a person's account or group is taken")?;
    let group = Group { name: name.into(), gid: number, members };
    check_line(&group)?;
    let mut after = groups.clone();
    after.push(group.clone());
    check_room(users, &after, &group.members, max_groups)?;
    *groups = after;
    Ok(number)
}

/// Takes the custom group `name` out of `groups`. The group as it was, or
/// why it cannot go; its number is the caller's to retire.
pub fn remove(users: &Table<User>, groups: &mut Table<Group>, name: &str) -> Result<Group, String> {
    let group = custom(groups, users, name)?.clone();
    groups.retain_entries(|g| !(g.name == group.name && g.gid == group.gid));
    Ok(group)
}

/// Renames the custom group `name` to `new`, which keeps its number, so
/// that its files stay its own. Why it cannot be, if it cannot.
pub fn rename(
    users: &Table<User>,
    groups: &mut Table<Group>,
    name: &str,
    new: &str,
) -> Result<(), String> {
    let gid = custom(groups, users, name)?.gid;
    check_new_name(new, users, groups)?;
    for group in groups.entries_mut().filter(|g| g.name == name && g.gid == gid) {
        group.name = new.into();
    }
    Ok(())
}

/// A change of a group's members.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Members {
    /// These, and no others.
    Set(Vec<String>),
    /// These taken out, then these put in: a name in both stays a member.
    Change {
        /// Those put in.
        add: Vec<String>,
        /// Those taken out.
        remove: Vec<String>,
    },
}

/// Changes the members of the custom group `name` in `groups` as `change`
/// says. Each account put in is a person's (ACC-101, ACC-113), and in at
/// most `max_groups` groups besides its own after (ACC-113); one there
/// already is kept as it is, and any name is taken out. The line may not
/// grow past [`LINE_MAX`] (ACC-113), but one longer already, written by
/// hand, may lose members. The members after, and whether they changed;
/// or why not, and `groups` is unchanged.
pub fn set_members(
    users: &Table<User>,
    groups: &mut Table<Group>,
    name: &str,
    change: &Members,
    max_groups: usize,
) -> Result<(Vec<String>, bool), String> {
    let group = custom(groups, users, name)?;
    let before = group.clone();
    let members = match change {
        Members::Set(names) => unique(names),
        Members::Change { add, remove } => {
            let mut kept: Vec<String> =
                before.members.iter().filter(|m| !remove.contains(m)).cloned().collect();
            kept.extend(unique(add));
            unique(&kept)
        }
    };
    if members == before.members {
        return Ok((members, false));
    }
    let added: Vec<String> =
        members.iter().filter(|m| !before.members.contains(m)).cloned().collect();
    for member in &added {
        check_member(users, member)?;
    }
    let changed = Group { name: before.name.clone(), gid: before.gid, members: members.clone() };
    if changed.to_string().len() > before.to_string().len() {
        check_line(&changed)?;
    }
    let mut after = groups.clone();
    for group in after.entries_mut().filter(|g| g.name == before.name && g.gid == before.gid) {
        group.members.clone_from(&members);
    }
    check_room(users, &after, &added, max_groups)?;
    *groups = after;
    Ok((members, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{groups, users};

    const MAX: usize = 32;

    fn people() -> Table<User> {
        users(
            "root:x:0:0:root:/:/system/commands/nukesh\n\
             alice:x:1000:1000::/users/alice:/system/commands/nukesh\n\
             bob:x:1001:1001::/users/bob:/system/commands/nukesh\n\
             web:x:105:105:A service of org.example.web:/shared/services/web:/system/commands/false\n",
        )
    }

    const GROUPS: &str = "root:x:0:\nadmins:x:10:alice\nalice:x:1000:\nbob:x:1001:\n\
                          web:x:105:\nweb-socket:x:106:\n# a note\nfamily:x:1002:alice\n";

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    fn group<'a>(groups: &'a Table<Group>, name: &str) -> &'a Group {
        groups.entries().find(|g| g.name == name).unwrap()
    }

    #[test]
    fn kinds_by_number_owner_and_name() {
        let users = people();
        let groups = groups(&format!("{GROUPS}console:x:1500:\nold:x:60000:\n"));
        let kind_of = |name: &str| kind(group(&groups, name), &users);
        assert_eq!(kind_of("family"), Kind::Custom);
        assert_eq!(kind_of("alice"), Kind::Account);
        for system in ["root", "admins", "web", "web-socket", "console", "old"] {
            assert_eq!(kind_of(system), Kind::System, "{system}");
        }
        assert_eq!(
            [Kind::Custom, Kind::Account, Kind::System].map(Kind::word),
            ["custom", "account", "system"]
        );
    }

    #[test]
    fn a_group_made_takes_the_next_number_no_one_had() {
        let users = people();
        let mut groups = groups(GROUPS);
        let made =
            add(&users, &mut groups, "photos", &names(&["bob", "alice", "bob"]), &[1003], MAX);
        assert_eq!(made, Ok(1004));
        assert_eq!(group(&groups, "photos").members, ["bob", "alice"]);
        assert!(
            groups.text().ends_with("# a note\nfamily:x:1002:alice\nphotos:x:1004:bob,alice\n")
        );
        assert_eq!(add(&users, &mut groups, "empty", &[], &[], MAX), Ok(1003));
        assert!(group(&groups, "empty").members.is_empty());
    }

    #[test]
    fn a_new_name_is_free_and_not_the_systems() {
        let users = people();
        let mut groups = groups(GROUPS);
        let before = groups.clone();
        let refused = |groups: &mut Table<Group>, name: &str| {
            add(&users, groups, name, &[], &[], MAX).unwrap_err()
        };
        assert_eq!(
            refused(&mut groups, "family"),
            "there is a group called family already: choose another name (ACC-111)"
        );
        assert_eq!(
            refused(&mut groups, "bob"),
            "there is a group called bob already: choose another name (ACC-111)"
        );
        for kept in ["admins", "console", "elevate-without-password", "nobody", "nogroup", "root"] {
            assert_eq!(
                refused(&mut groups, kept),
                format!(
                    "{kept} is kept for the system's own groups: choose another name (ACC-111)"
                )
            );
        }
        assert!(refused(&mut groups, "chat-socket").starts_with("names that end in -socket"));
        assert!(refused(&mut groups, "Family").contains("cannot be a name"));
        assert_eq!(groups, before);
        // An account whose own group is gone still has its name.
        let mut no_own = crate::groups("root:x:0:\n");
        assert_eq!(
            add(&users, &mut no_own, "alice", &[], &[], MAX).unwrap_err(),
            "there is an account called alice already, and a group cannot have an account's \
             name (ACC-111)"
        );
    }

    #[test]
    fn members_are_peoples_accounts() {
        let users = people();
        let mut groups = groups(GROUPS);
        let before = groups.clone();
        let refused = |groups: &mut Table<Group>, member: &str| {
            add(&users, groups, "photos", &names(&[member]), &[], MAX).unwrap_err()
        };
        assert_eq!(
            refused(&mut groups, "carol"),
            "there is no account called carol; `user list` shows the accounts (ACC-101)"
        );
        assert_eq!(
            refused(&mut groups, "web"),
            "web is a service's account: a service is given a group by its service file's \
             `groups` (ACC-113)"
        );
        assert_eq!(refused(&mut groups, "root"), "root is not a person's account (ACC-113)");
        assert_eq!(
            refused(&mut groups, "x\n<86>authd: forged"),
            "there is no account called x?<86>authd: forged; `user list` shows the accounts \
             (ACC-101)"
        );
        assert_eq!(groups, before);
    }

    #[test]
    fn only_custom_groups_change() {
        let users = people();
        let mut groups = groups(GROUPS);
        let before = groups.clone();
        let refused = |groups: &mut Table<Group>, name: &str| {
            set_members(&users, groups, name, &Members::Set(names(&["bob"])), MAX).unwrap_err()
        };
        assert_eq!(
            refused(&mut groups, "nothing"),
            "there is no group called nothing; `group list` shows the groups (ACC-110)"
        );
        assert_eq!(
            refused(&mut groups, "admins"),
            "admins is a system group: `user set --admin NAME` puts an account in it (ACC-112)"
        );
        assert_eq!(
            refused(&mut groups, "alice"),
            "alice is the own group of the account alice, which goes with it: `group` changes \
             the groups made with `group add` (ACC-112)"
        );
        assert_eq!(
            refused(&mut groups, "web-socket"),
            "web-socket is a system group, which `group` does not change (ACC-112)"
        );
        assert!(remove(&users, &mut groups, "bob").unwrap_err().contains("(ACC-112)"));
        assert!(rename(&users, &mut groups, "admins", "staff").unwrap_err().contains("(ACC-112)"));
        assert_eq!(groups, before);
    }

    #[test]
    fn members_are_set_or_changed() {
        let users = people();
        let mut groups = groups(GROUPS);
        let set = |groups: &mut Table<Group>, change: &Members| {
            set_members(&users, groups, "family", change, MAX)
        };
        let both = Members::Set(names(&["bob", "alice", "", "bob"]));
        assert_eq!(set(&mut groups, &both), Ok((names(&["bob", "alice"]), true)));
        assert_eq!(set(&mut groups, &both), Ok((names(&["bob", "alice"]), false)));
        let change = Members::Change { add: names(&["alice"]), remove: names(&["bob", "carol"]) };
        assert_eq!(set(&mut groups, &change), Ok((names(&["alice"]), true)));
        // A name both taken out and put in stays, at the end.
        let both_ways =
            Members::Change { add: names(&["bob", "alice"]), remove: names(&["alice"]) };
        assert_eq!(set(&mut groups, &both_ways), Ok((names(&["bob", "alice"]), true)));
        assert_eq!(set(&mut groups, &Members::Set(Vec::new())), Ok((Vec::new(), true)));
        assert!(groups.text().contains("\nfamily:x:1002:\n"));
        // One put in is checked; a name there already, by hand, is kept.
        let mut by_hand = crate::groups("family:x:1002:alice,web\n");
        let add_root = Members::Change { add: names(&["root"]), remove: Vec::new() };
        assert!(set(&mut by_hand, &add_root).unwrap_err().contains("(ACC-113)"));
        let add_bob = Members::Change { add: names(&["bob"]), remove: Vec::new() };
        assert_eq!(set(&mut by_hand, &add_bob), Ok((names(&["alice", "web", "bob"]), true)));
    }

    #[test]
    fn a_member_is_in_32_groups_at_most() {
        let users = people();
        let mut text = String::from("alice:x:1000:\nbob:x:1001:\n");
        for n in 0..32 {
            text.push_str(&format!("g{n}:x:{}:bob\n", 2000 + n));
        }
        let mut groups = groups(&text);
        let before = groups.clone();
        assert_eq!(
            add(&users, &mut groups, "one-more", &names(&["alice", "bob"]), &[], MAX),
            Err("bob would be in 33 groups besides their own, and a session takes 32 at most \
                 (ACC-113)"
                .into())
        );
        assert_eq!(groups, before);
        assert_eq!(add(&users, &mut groups, "for-alice", &names(&["alice"]), &[], MAX), Ok(1002));
        let bob = Members::Change { add: names(&["bob"]), remove: Vec::new() };
        assert!(
            set_members(&users, &mut groups, "for-alice", &bob, MAX).unwrap_err().contains("33")
        );
    }

    #[test]
    fn a_line_fits_what_the_c_library_reads() {
        // Accounts with names of 32 characters: each takes 33 bytes of the
        // line with its comma.
        let mut passwd = String::new();
        let mut all = Vec::new();
        for n in 0..16 {
            let name = format!("{}{n:x}", "a".repeat(31));
            passwd.push_str(&format!(
                "{name}:x:{}:{}::/users/{name}:/bin/sh\n",
                1000 + n,
                1000 + n
            ));
            all.push(name);
        }
        let users = users(&passwd);
        let mut groups = groups("");
        // "family:x:1016:" is 14 bytes, and 15 members 15 * 33 - 1 = 494.
        assert_eq!(add(&users, &mut groups, "family", &all[..15], &[], MAX), Ok(1016));
        assert_eq!(group(&groups, "family").to_string().len(), 508);
        let before = groups.clone();
        let one_more = Members::Change { add: vec![all[15].clone()], remove: Vec::new() };
        assert_eq!(
            set_members(&users, &mut groups, "family", &one_more, MAX),
            Err("the group file's line for family would be 542 bytes with its newline, and \
                 programs read 511 at most: give the group fewer members, or members with \
                 shorter names (ACC-113)"
                .into())
        );
        assert_eq!(groups, before);
        // 510 bytes fit, 511 do not.
        let at = |length: usize| Group { name: "x".repeat(length - 8), gid: 1000, members: vec![] };
        assert_eq!(at(510).to_string().len(), 510);
        assert_eq!(check_line(&at(510)), Ok(()));
        assert!(check_line(&at(511)).unwrap_err().contains("would be 512 bytes"));
        // A line too long already, written by hand, loses members.
        let mut by_hand = crate::groups(&format!("family:x:1016:{}\n", all.join(",")));
        let fewer = Members::Change { add: Vec::new(), remove: vec![all[0].clone()] };
        assert!(set_members(&users, &mut by_hand, "family", &fewer, MAX).unwrap().1);
    }

    #[test]
    fn removed_and_renamed_groups_keep_the_rest() {
        let users = people();
        let mut groups = groups(GROUPS);
        assert_eq!(rename(&users, &mut groups, "family", "household"), Ok(()));
        assert!(groups.text().ends_with("# a note\nhousehold:x:1002:alice\n"));
        assert!(rename(&users, &mut groups, "household", "admins").unwrap_err().contains("kept"));
        assert!(rename(&users, &mut groups, "household", "bob").unwrap_err().contains("already"));
        let removed = remove(&users, &mut groups, "household").unwrap();
        assert_eq!((removed.name.as_str(), removed.gid), ("household", 1002));
        assert!(groups.text().ends_with("web-socket:x:106:\n# a note\n"));
        assert_eq!(
            remove(&users, &mut groups, "household").unwrap_err(),
            no_such_group("household")
        );
    }
}
