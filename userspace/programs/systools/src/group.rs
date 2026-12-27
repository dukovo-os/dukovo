// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! group(8): the groups people make, which administrators put people's
//! accounts in and share files through (ADR 1114).
//!
//! `list` and `show` read the passwd and group files, as anyone may.
//! `add`, `remove`, `rename` and `members` ask authd(8), which alone
//! changes the group file and refuses everyone but an administrator
//! inside elevate; its refusals, with their IDs ACC-111 to ACC-113, are
//! printed as they are. The command finds ACC-110, that there is no such
//! group, itself first, as `user` finds ACC-101.
//!
//! `list --json` and `show --json` are what the web console's Groups
//! section reads. Neither says anything of a member's kind of account.
//! The boot test `accounts` runs the command (`accounttest.c`).

use std::ffi::OsStr;
use std::fmt::Write as _;

use accounts::group::{self, Kind, Members};
use accounts::request::Request;
use accounts::{Group, Table, User};
use serde::Serialize;

use crate::account::{self, done};
use crate::account_errors;
use crate::args::{Arg, Args};
use crate::util::{self, Fail, fail, usage};

/// What `group --help` prints.
const HELP: &str = "Usage: group list [--json]\n       \
                    group show [--json] name\n       \
                    group add [--members NAME,...]... name\n       \
                    group remove [--yes] name\n       \
                    group rename name new-name\n       \
                    group members name\n       \
                    group members name [--add NAME,...]... [--remove NAME,...]...\n       \
                    group members name --set NAME,...";

/// What a command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    List {
        json: bool,
    },
    Show {
        json: bool,
        name: String,
    },
    Add {
        name: String,
        members: Vec<String>,
    },
    Remove {
        name: String,
    },
    Rename {
        name: String,
        new: String,
    },
    /// The members of `name`, changed as `change` says, or only told when
    /// there is none.
    Members {
        name: String,
        change: Option<Members>,
    },
}

/// group(8): makes, lists, shows, renames and removes the groups people
/// make, and sets their members.
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let Some(subcommand) = args.subcommand() else {
        return match args.next()? {
            Some(Arg::Long(l)) if l == "help" => {
                println!("{HELP}");
                Ok(0)
            }
            Some(other) => Err(args.unknown(&other)),
            None => {
                Err(usage(format!("which? list, show, add, remove, rename or members\n{HELP}")))
            }
        };
    };
    run(parse(&subcommand, args)?)
}

/// The options and operands a subcommand was given.
#[derive(Default)]
struct Given {
    names: Vec<String>,
    json: bool,
    members: Vec<String>,
    add: Option<Vec<String>>,
    remove: Option<Vec<String>>,
    set: Option<Vec<String>>,
}

impl Given {
    /// The names given, which are `count` of them.
    fn names(self, count: usize, what: &str) -> Result<Vec<String>, Fail> {
        match self.names.get(count) {
            Some(extra) => Err(usage(format!("unexpected argument '{extra}'"))),
            None if self.names.len() < count => Err(usage(what.into())),
            None => Ok(self.names),
        }
    }
}

/// The names `text` lists, with commas between them and spaces around
/// them allowed; an empty list is none.
fn names_in(text: &str) -> Vec<String> {
    text.split(',').map(str::trim).filter(|n| !n.is_empty()).map(String::from).collect()
}

/// Reads the options of a subcommand that takes `takes` of them, and its
/// operands.
fn read(args: &mut Args, takes: &[&str]) -> Result<Given, Fail> {
    let mut given = Given::default();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Operand(operand) => given.names.push(
                operand.into_string().map_err(|_| usage("a name is letters and digits".into()))?,
            ),
            Arg::Long(ref l) if takes.contains(&l.as_str()) => match l.as_str() {
                "json" => given.json = true,
                "yes" => {}
                "members" => given.members.extend(names_in(&args.text()?)),
                "add" => given.add.get_or_insert_default().extend(names_in(&args.text()?)),
                "remove" => given.remove.get_or_insert_default().extend(names_in(&args.text()?)),
                "set" => given.set.get_or_insert_default().extend(names_in(&args.text()?)),
                _ => return Err(args.unknown(&arg)),
            },
            Arg::Short('y') if takes.contains(&"yes") => {}
            other => return Err(args.unknown(&other)),
        }
    }
    Ok(given)
}

/// The command `subcommand` and the rest of `args` ask for.
fn parse(subcommand: &OsStr, args: &mut Args) -> Result<Command, Fail> {
    match subcommand.to_str() {
        Some("list") => {
            let given = read(args, &["json"])?;
            let json = given.json;
            given.names(0, "")?;
            Ok(Command::List { json })
        }
        Some("show") => {
            let given = read(args, &["json"])?;
            let json = given.json;
            let [name] = given.names(1, "group show needs a name")?.try_into().unwrap_or_default();
            Ok(Command::Show { json, name })
        }
        Some("add") => {
            let mut given = read(args, &["members"])?;
            let members = std::mem::take(&mut given.members);
            let [name] = given.names(1, "group add needs a name")?.try_into().unwrap_or_default();
            accounts::check_name(&name).map_err(usage)?;
            Ok(Command::Add { name, members })
        }
        Some("remove") => {
            // `--yes` is taken and asks nothing: nothing is deleted.
            let given = read(args, &["yes"])?;
            let [name] =
                given.names(1, "group remove needs a name")?.try_into().unwrap_or_default();
            Ok(Command::Remove { name })
        }
        Some("rename") => {
            let given = read(args, &[])?;
            let [name, new] = given
                .names(2, "group rename needs the name and the new name")?
                .try_into()
                .unwrap_or_default();
            accounts::check_name(&new).map_err(usage)?;
            Ok(Command::Rename { name, new })
        }
        Some("members") => {
            let mut given = read(args, &["add", "remove", "set"])?;
            let change = members_change(&mut given)?;
            let [name] =
                given.names(1, "group members needs a name")?.try_into().unwrap_or_default();
            Ok(Command::Members { name, change })
        }
        _ => Err(usage(format!("no such command: {}\n{HELP}", subcommand.to_string_lossy()))),
    }
}

/// What `--set`, `--add` and `--remove` ask for; none when they were not
/// given.
fn members_change(given: &mut Given) -> Result<Option<Members>, Fail> {
    match (given.set.take(), given.add.take(), given.remove.take()) {
        (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
            Err(usage("--set gives all the members, so it cannot go with --add or --remove".into()))
        }
        (Some(members), None, None) => Ok(Some(Members::Set(members))),
        (None, None, None) => Ok(None),
        (None, add, remove) => Ok(Some(Members::Change {
            add: add.unwrap_or_default(),
            remove: remove.unwrap_or_default(),
        })),
    }
}

/// Does what `command` says.
fn run(command: Command) -> Result<i32, Fail> {
    match command {
        Command::List { json } => {
            let (users, groups) = read_files()?;
            print!(
                "{}",
                if json { list_json(&users, &groups)? } else { list_text(&users, &groups) }
            );
            Ok(0)
        }
        Command::Show { json, name } => {
            let (users, groups) = read_files()?;
            let group = find(&groups, &name)?;
            print!("{}", if json { show_json(group, &users)? } else { show_text(group, &users) });
            Ok(0)
        }
        Command::Add { name, members } => {
            let answer =
                account::ask(&Request::GroupAdd { name: name.clone(), members: members.clone() })?;
            done(answer, |number| println!("{}", made(&name, number, &members)))
        }
        Command::Remove { name } => {
            find(&read_files()?.1, &name)?;
            let answer = account::ask(&Request::GroupRemove { name: name.clone() })?;
            done(answer, |number| println!("{}", removed(&name, number)))
        }
        Command::Rename { name, new } => {
            find(&read_files()?.1, &name)?;
            let answer =
                account::ask(&Request::GroupRename { name: name.clone(), new: new.clone() })?;
            done(answer, |_| println!("Renamed the group {name} to {new}."))
        }
        Command::Members { name, change: None } => {
            let (users, groups) = read_files()?;
            println!("{}", members_told(&name, &members(find(&groups, &name)?, &users)));
            Ok(0)
        }
        Command::Members { name, change: Some(change) } => {
            find(&read_files()?.1, &name)?;
            let answer = account::ask(&Request::GroupMembers { name: name.clone(), change })?;
            done(answer, |members| println!("{}", members_told(&name, &names_in(members))))
        }
    }
}

/// The passwd and group files as they are.
fn read_files() -> Result<(Table<User>, Table<Group>), Fail> {
    let read = |path: &str| std::fs::read_to_string(path).map_err(|e| util::failed(&path, e));
    Ok((accounts::users(&read(accounts::PASSWD)?), accounts::groups(&read(accounts::GROUP)?)))
}

/// The group `name`, or ACC-110.
fn find<'a>(groups: &'a Table<Group>, name: &str) -> Result<&'a Group, Fail> {
    groups.entries().find(|g| g.name == name).ok_or_else(|| account_errors::no_such_group(name))
}

/// `names` as a sentence lists them, or `none`.
fn listed(names: &[String]) -> String {
    if names.is_empty() { "none".into() } else { names.join(", ") }
}

/// What `group add` says of the group it made, number `number`.
fn made(name: &str, number: &str, members: &[String]) -> String {
    let mut said = format!("Made the group {name}, number {number}.");
    let mut once: Vec<&String> = Vec::new();
    for member in members {
        if !once.contains(&member) {
            once.push(member);
        }
    }
    if !once.is_empty() {
        let names: Vec<String> = once.into_iter().cloned().collect();
        let _ = write!(
            said,
            "\nIts members: {}. Each has it from their next sign-in.",
            names.join(", ")
        );
    }
    said
}

/// What `group remove` says of the group it removed, number `number`.
fn removed(name: &str, number: &str) -> String {
    format!(
        "Removed the group {name}. Its number, {number}, is never given again: files of the \
         group keep it until chgrp gives them another."
    )
}

/// What `group members` says of the members of `name`.
fn members_told(name: &str, members: &[String]) -> String {
    if members.is_empty() {
        format!("{name} has no members.")
    } else {
        format!(
            "{name}'s members: {}. A change counts from each person's next sign-in.",
            members.join(", ")
        )
    }
}

/// A custom group as `list --json` gives it.
#[derive(Debug, Serialize)]
struct Listed<'a> {
    name: &'a str,
    number: u32,
    members: &'a [String],
}

/// What `list --json` writes.
#[derive(Debug, Serialize)]
struct List<'a> {
    groups: Vec<Listed<'a>>,
}

/// A group as `show --json` gives it.
#[derive(Debug, Serialize)]
struct Shown<'a> {
    name: &'a str,
    number: u32,
    kind: &'static str,
    members: &'a [String],
}

/// The custom groups, in the order of the file.
fn custom_groups<'a>(
    users: &'a Table<User>,
    groups: &'a Table<Group>,
) -> impl Iterator<Item = &'a Group> {
    groups.entries().filter(|g| group::kind(g, users) == Kind::Custom)
}

/// `group list`: the custom groups in a table.
fn list_text(users: &Table<User>, groups: &Table<Group>) -> String {
    let mut text = format!("{:<16} {:>6}  MEMBERS\n", "NAME", "NUMBER");
    for group in custom_groups(users, groups) {
        let line = format!("{:<16} {:>6}  {}", group.name, group.gid, group.members.join(", "));
        text.push_str(line.trim_end());
        text.push('\n');
    }
    text
}

/// `group list --json`.
fn list_json(users: &Table<User>, groups: &Table<Group>) -> Result<String, Fail> {
    let groups = custom_groups(users, groups)
        .map(|g| Listed { name: &g.name, number: g.gid, members: &g.members })
        .collect();
    serde_json::to_string(&List { groups }).map(|json| json + "\n").map_err(|e| fail(e.to_string()))
}

/// The names of those who are in `group`, whom it lists or, for the group of
/// everyone, not.
fn members(group: &Group, users: &Table<User>) -> Vec<String> {
    let unlisted = users.entries().filter(|user| accounts::is_member(user, group));
    let unlisted = unlisted.map(|user| &user.name).filter(|name| !group.members.contains(name));
    group.members.iter().chain(unlisted).cloned().collect()
}

/// `group show`: any group, whole.
fn show_text(group: &Group, users: &Table<User>) -> String {
    let kind = match group::kind(group, users) {
        Kind::Account => {
            let owner = users.entries().find(|u| u.is_person() && u.gid == group.gid);
            let owner = owner.map_or(group.name.as_str(), |u| u.name.as_str());
            format!("account (the own group of the account {owner})")
        }
        other => other.word().into(),
    };
    format!(
        "Name:     {}\nNumber:   {}\nKind:     {kind}\nMembers:  {}\n",
        group.name,
        group.gid,
        listed(&members(group, users))
    )
}

/// `group show --json`.
fn show_json(group: &Group, users: &Table<User>) -> Result<String, Fail> {
    let members = members(group, users);
    let shown = Shown {
        name: &group.name,
        number: group.gid,
        kind: group::kind(group, users).word(),
        members: &members,
    };
    serde_json::to_string(&shown).map(|json| json + "\n").map_err(|e| fail(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWD: &str = "root:x:0:0::/:/bin/sh\nalice:x:1000:1000::/users/alice:/bin/sh\n\
                          bob:x:1001:1001::/users/bob:/bin/sh\n";
    const GROUP: &str = "root:x:0:\nadmins:x:10:alice\nalice:x:1000:\nbob:x:1001:\n\
                         family:x:1002:alice,bob\nclub:x:1003:\nweb-socket:x:301:\n";

    fn parsed(items: &[&str]) -> Result<Command, Fail> {
        let mut args = Args::new("group", items.iter().map(Into::into).collect());
        let subcommand = args.subcommand().expect("a subcommand");
        parse(&subcommand, &mut args)
    }

    fn refused(items: &[&str]) -> String {
        let fail = parsed(items).expect_err("a refusal");
        assert!(fail.usage, "{items:?}: {}", fail.message);
        fail.message
    }

    fn strings(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_string()).collect()
    }

    #[test]
    fn each_subcommand_reads_its_options_and_names() {
        assert_eq!(parsed(&["list"]).unwrap(), Command::List { json: false });
        assert_eq!(parsed(&["list", "--json"]).unwrap(), Command::List { json: true });
        assert_eq!(
            parsed(&["show", "--json", "family"]).unwrap(),
            Command::Show { json: true, name: "family".into() }
        );
        assert_eq!(
            parsed(&["add", "family"]).unwrap(),
            Command::Add { name: "family".into(), members: Vec::new() }
        );
        assert_eq!(
            parsed(&["remove", "--yes", "family"]).unwrap(),
            Command::Remove { name: "family".into() }
        );
        assert_eq!(
            parsed(&["remove", "family"]).unwrap(),
            Command::Remove { name: "family".into() }
        );
        assert_eq!(
            parsed(&["rename", "family", "household"]).unwrap(),
            Command::Rename { name: "family".into(), new: "household".into() }
        );
        assert_eq!(
            parsed(&["members", "family"]).unwrap(),
            Command::Members { name: "family".into(), change: None }
        );
    }

    #[test]
    fn members_are_comma_lists_that_may_repeat_and_have_spaces() {
        assert_eq!(
            parsed(&["add", "--members", "alice, bob", "--members", "carol,", "family"]).unwrap(),
            Command::Add { name: "family".into(), members: strings(&["alice", "bob", "carol"]) }
        );
        assert_eq!(
            parsed(&["members", "family", "--add", "a,b", "--add", "c", "--remove", "d"]).unwrap(),
            Command::Members {
                name: "family".into(),
                change: Some(Members::Change {
                    add: strings(&["a", "b", "c"]),
                    remove: strings(&["d"])
                })
            }
        );
        assert_eq!(
            parsed(&["members", "--remove=bob", "family"]).unwrap(),
            Command::Members {
                name: "family".into(),
                change: Some(Members::Change { add: Vec::new(), remove: strings(&["bob"]) })
            }
        );
    }

    #[test]
    fn set_with_nothing_empties_the_group() {
        assert_eq!(
            parsed(&["members", "--set", "", "family"]).unwrap(),
            Command::Members { name: "family".into(), change: Some(Members::Set(Vec::new())) }
        );
        assert_eq!(
            parsed(&["members", "family", "--set", "alice, bob"]).unwrap(),
            Command::Members {
                name: "family".into(),
                change: Some(Members::Set(strings(&["alice", "bob"])))
            }
        );
    }

    #[test]
    fn set_cannot_go_with_add_or_remove() {
        for items in [
            ["members", "--set", "a", "--add", "b", "family"],
            ["members", "--set", "a", "--remove", "b", "family"],
            ["members", "--add", "b", "--set", "a", "family"],
        ] {
            assert!(refused(&items).starts_with("--set gives all the members"), "{items:?}");
        }
    }

    #[test]
    fn every_mistake_in_the_command_line_is_a_usage_error() {
        assert_eq!(refused(&["show"]), "group show needs a name");
        assert_eq!(refused(&["add"]), "group add needs a name");
        assert_eq!(refused(&["remove"]), "group remove needs a name");
        assert_eq!(refused(&["rename", "family"]), "group rename needs the name and the new name");
        assert_eq!(refused(&["members"]), "group members needs a name");
        assert_eq!(refused(&["list", "family"]), "unexpected argument 'family'");
        assert_eq!(refused(&["show", "a", "b"]), "unexpected argument 'b'");
        assert_eq!(refused(&["rename", "a", "b", "c"]), "unexpected argument 'c'");
        assert_eq!(refused(&["list", "--yes"]), "unrecognized option '--yes'");
        assert_eq!(refused(&["add", "--json", "x"]), "unrecognized option '--json'");
        assert_eq!(refused(&["show", "--members", "a", "x"]), "unrecognized option '--members'");
        assert_eq!(refused(&["rename", "--yes", "a", "b"]), "unrecognized option '--yes'");
        assert_eq!(refused(&["remove", "-x", "a"]), "invalid option -- 'x'");
        assert_eq!(refused(&["members", "--add"]), "an option needs a value");
        assert!(refused(&["frobnicate"]).starts_with("no such command: frobnicate\nUsage: group"));
    }

    #[test]
    fn a_name_that_is_no_name_is_a_usage_error_with_no_id() {
        for items in [["add", "Family"], ["add", "a b"], ["add", "-x"]] {
            let fail = parsed(&items).expect_err("refused");
            assert!(fail.usage && !fail.message.contains("ACC-"), "{items:?}: {}", fail.message);
        }
        let message = refused(&["rename", "family", "has space"]);
        assert!(!message.contains("ACC-"), "{message}");
    }

    #[test]
    fn a_subcommand_is_needed_and_help_is_given() {
        let mut args = Args::new("group", Vec::new());
        let fail = main(&mut args).expect_err("which?");
        assert!(fail.usage && fail.message.starts_with("which? list, show, add"));
        let mut args = Args::new("group", vec!["--help".into()]);
        assert_eq!(main(&mut args).unwrap(), 0);
        let mut args = Args::new("group", vec!["--bogus".into()]);
        assert_eq!(main(&mut args).expect_err("unknown").message, "unrecognized option '--bogus'");
    }

    #[test]
    fn list_shows_the_custom_groups_alone() {
        let (users, groups) = (accounts::users(PASSWD), accounts::groups(GROUP));
        assert_eq!(
            list_text(&users, &groups),
            "NAME             NUMBER  MEMBERS\n\
             family             1002  alice, bob\n\
             club               1003\n"
        );
        assert_eq!(list_text(&users, &accounts::groups("")), "NAME             NUMBER  MEMBERS\n");
    }

    #[test]
    fn list_json_is_what_the_console_reads() {
        let (users, groups) = (accounts::users(PASSWD), accounts::groups(GROUP));
        assert_eq!(
            list_json(&users, &groups).unwrap(),
            "{\"groups\":[{\"name\":\"family\",\"number\":1002,\"members\":[\"alice\",\"bob\"]},\
             {\"name\":\"club\",\"number\":1003,\"members\":[]}]}\n"
        );
        assert_eq!(list_json(&users, &accounts::groups("")).unwrap(), "{\"groups\":[]}\n");
    }

    #[test]
    fn show_says_each_kind_of_group() {
        let (users, groups) = (accounts::users(PASSWD), accounts::groups(GROUP));
        let show = |name| show_text(find(&groups, name).unwrap(), &users);
        assert_eq!(
            show("family"),
            "Name:     family\nNumber:   1002\nKind:     custom\nMembers:  alice, bob\n"
        );
        assert_eq!(
            show("club"),
            "Name:     club\nNumber:   1003\nKind:     custom\nMembers:  none\n"
        );
        assert_eq!(
            show("bob"),
            "Name:     bob\nNumber:   1001\nKind:     account (the own group of the account \
             bob)\nMembers:  none\n"
        );
        assert_eq!(
            show("admins"),
            "Name:     admins\nNumber:   10\nKind:     system\nMembers:  alice\n"
        );
        assert!(show("web-socket").contains("Kind:     system\n"));
    }

    #[test]
    fn show_json_names_the_kind_and_nothing_of_the_members_accounts() {
        let (users, groups) = (accounts::users(PASSWD), accounts::groups(GROUP));
        let show = |name| show_json(find(&groups, name).unwrap(), &users).unwrap();
        assert_eq!(
            show("family"),
            "{\"name\":\"family\",\"number\":1002,\"kind\":\"custom\",\
             \"members\":[\"alice\",\"bob\"]}\n"
        );
        assert!(show("alice").contains("\"kind\":\"account\""));
        assert!(show("root").contains("\"kind\":\"system\""));
    }

    #[test]
    fn a_group_that_is_not_there_is_acc_110_from_the_command() {
        let groups = accounts::groups(GROUP);
        let fail = find(&groups, "nothing").expect_err("no group");
        assert_eq!(fail.message, accounts::group::no_such_group("nothing"));
        assert!(fail.message.ends_with("(ACC-110)") && !fail.usage);
    }

    #[test]
    fn the_answers_are_sentences() {
        assert_eq!(made("family", "1002", &[]), "Made the group family, number 1002.");
        assert_eq!(
            made("family", "1002", &strings(&["alice", "bob", "alice"])),
            "Made the group family, number 1002.\nIts members: alice, bob. Each has it from \
             their next sign-in."
        );
        assert_eq!(
            removed("family", "1002"),
            "Removed the group family. Its number, 1002, is never given again: files of the \
             group keep it until chgrp gives them another."
        );
        assert_eq!(
            members_told("family", &strings(&["alice", "bob"])),
            "family's members: alice, bob. A change counts from each person's next sign-in."
        );
        assert_eq!(members_told("family", &[]), "family has no members.");
        assert_eq!(names_in("alice,bob"), strings(&["alice", "bob"]));
        assert!(names_in("").is_empty());
    }
}
