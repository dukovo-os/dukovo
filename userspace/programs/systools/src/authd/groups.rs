// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The groups people make (ADR 1114): authd makes, removes and renames
//! them and sets their members, for group(8) and the web console, by the
//! rules of [`accounts::group`]. Only root asks, as an administrator
//! inside elevate, and every request is refused alike to anyone else,
//! whatever groups there are. Each change is in the audit log.
//!
//! A session takes its groups as it starts, so a change counts from each
//! member's next sign-in.

use accounts::group::{self, Members};
use accounts::request::Answer;

use super::{Files, Peer, read_text, replace, retire};
use crate::util;

/// What a request of these answers anyone but root.
const ROOT_ONLY: &str = "only an administrator, inside elevate, changes groups";

/// The most groups a session takes besides its own (radix-names(2)).
const GROUPS_MAX: usize = radix_abi::names::GROUPS_MAX as usize;

/// `group add`: makes the group `name` with `members`. Its answer is its
/// number.
pub(super) fn add(files: Files, name: &str, members: &[String], peer: Peer) -> Answer {
    if !peer.is_root() {
        return Answer::Refused(ROOT_ONLY.into());
    }
    let Files { users, mut groups, .. } = files;
    let retired = match read_text(accounts::RETIRED) {
        Ok(text) => accounts::retired(&text),
        Err(err) => return Answer::Refused(format!("cannot read {}: {err}", accounts::RETIRED)),
    };
    let number = match group::add(&users, &mut groups, name, members, &retired, GROUPS_MAX) {
        Ok(number) => number,
        Err(why) => return Answer::Refused(why),
    };
    if let Err(why) = replace(accounts::GROUP, &groups.text(), 0o644) {
        return Answer::Refused(why);
    }
    audit!(
        "made the group {name} ({number}), with {}, for process {} (user {})",
        listed(members),
        peer.process,
        peer.user
    );
    Answer::Done(number.to_string())
}

/// `group remove`: takes the group `name` away and retires its number, so
/// that no account or group gets it again and its files stay no one
/// else's. Its answer is the number.
pub(super) fn remove(files: Files, name: &str, peer: Peer) -> Answer {
    if !peer.is_root() {
        return Answer::Refused(ROOT_ONLY.into());
    }
    let Files { users, mut groups, .. } = files;
    let removed = match group::remove(&users, &mut groups, name) {
        Ok(removed) => removed,
        Err(why) => return Answer::Refused(why),
    };
    // Its number first, so that it is never given again, whatever fails
    // after.
    let day = util::local_time(util::now_ns() as i64 / 1_000_000_000, "%Y-%m-%d");
    let written = retire(removed.gid, &removed.name, &day)
        .and_then(|()| replace(accounts::GROUP, &groups.text(), 0o644));
    if let Err(why) = written {
        return Answer::Refused(why);
    }
    audit!(
        "removed the group {name} ({}), which had {}, for process {} (user {}); its number is \
         retired",
        removed.gid,
        listed(&removed.members),
        peer.process,
        peer.user
    );
    Answer::Done(removed.gid.to_string())
}

/// `group rename`: the group `name` is called `new`, with its number.
pub(super) fn rename(files: Files, name: &str, new: &str, peer: Peer) -> Answer {
    if !peer.is_root() {
        return Answer::Refused(ROOT_ONLY.into());
    }
    let Files { users, mut groups, .. } = files;
    if let Err(why) = group::rename(&users, &mut groups, name, new) {
        return Answer::Refused(why);
    }
    if let Err(why) = replace(accounts::GROUP, &groups.text(), 0o644) {
        return Answer::Refused(why);
    }
    audit!("renamed the group {name} to {new}, for process {} (user {})", peer.process, peer.user);
    Answer::Done(String::new())
}

/// `group members`: changes the members of the group `name`. Its answer
/// is the members after, joined by commas; the file is written only when
/// they changed.
pub(super) fn members(files: Files, name: &str, change: &Members, peer: Peer) -> Answer {
    if !peer.is_root() {
        return Answer::Refused(ROOT_ONLY.into());
    }
    let Files { users, mut groups, .. } = files;
    let before = groups.entries().find(|g| g.name == name).map(|g| g.members.clone());
    let (after, changed) = match group::set_members(&users, &mut groups, name, change, GROUPS_MAX) {
        Ok(members) => members,
        Err(why) => return Answer::Refused(why),
    };
    if changed {
        if let Err(why) = replace(accounts::GROUP, &groups.text(), 0o644) {
            return Answer::Refused(why);
        }
        let before = before.unwrap_or_default();
        let added: Vec<String> = after.iter().filter(|m| !before.contains(m)).cloned().collect();
        let taken: Vec<String> = before.iter().filter(|m| !after.contains(m)).cloned().collect();
        audit!(
            "changed the members of the group {name}: put in {}, took out {}, for process {} \
             (user {})",
            listed(&added),
            listed(&taken),
            peer.process,
            peer.user
        );
    }
    Answer::Done(after.join(","))
}

/// `names` as the audit log says them.
fn listed(names: &[String]) -> String {
    if names.is_empty() { "no one".into() } else { names.join(", ") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Files {
        Files {
            users: accounts::users(
                "root:x:0:0::/:/bin/sh\nalice:x:1000:1000::/users/alice:/bin/sh\n\
                 bob:x:1001:1001::/users/bob:/bin/sh\n",
            ),
            groups: accounts::groups(
                "admins:x:10:alice\nalice:x:1000:\nbob:x:1001:\nfamily:x:1002:alice\n",
            ),
            passwords: accounts::passwords(""),
            sharing: accounts::passwords(""),
            lifecycle: super::super::Lifecycle::default(),
        }
    }

    const ROOT: Peer = Peer { process: 9, user: 0, login: 0 };

    #[test]
    fn only_root_changes_groups_and_hears_nothing_of_them_first() {
        let alice = Peer { process: 9, user: 1000, login: 0 };
        let refused = Answer::Refused(ROOT_ONLY.into());
        // The same words whether the group is there or not.
        for name in ["family", "nothing", "admins"] {
            assert_eq!(add(files(), name, &[], alice), refused, "{name}");
            assert_eq!(remove(files(), name, alice), refused, "{name}");
            assert_eq!(rename(files(), name, "other", alice), refused, "{name}");
            let change = Members::Set(vec!["bob".into()]);
            assert_eq!(members(files(), name, &change, alice), refused, "{name}");
        }
    }

    #[test]
    fn refusals_change_no_file() {
        // Each is refused with its own words before anything is written: a
        // write here would fail, as a test may not write to /system.
        assert_eq!(
            remove(files(), "nothing", ROOT),
            Answer::Refused(group::no_such_group("nothing"))
        );
        let Answer::Refused(why) = rename(files(), "alice", "ally", ROOT) else { panic!() };
        assert!(why.ends_with("(ACC-112)"), "{why}");
        let Answer::Refused(why) = rename(files(), "family", "bob", ROOT) else { panic!() };
        assert!(why.ends_with("(ACC-111)"), "{why}");
        let root = Members::Change { add: vec!["root".into()], remove: Vec::new() };
        let Answer::Refused(why) = members(files(), "family", &root, ROOT) else { panic!() };
        assert!(why.ends_with("(ACC-113)"), "{why}");
    }

    #[test]
    fn members_that_do_not_change_write_nothing_and_are_answered() {
        let same = Members::Change { add: vec!["alice".into()], remove: vec!["carol".into()] };
        assert_eq!(members(files(), "family", &same, ROOT), Answer::Done("alice".into()));
    }

    #[test]
    fn the_audit_log_names_who_or_no_one() {
        assert_eq!(listed(&[]), "no one");
        assert_eq!(listed(&["alice".into(), "bob".into()]), "alice, bob");
    }
}
