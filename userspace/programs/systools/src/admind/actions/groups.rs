// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The groups' actions (ADR 1114): the groups administrators make of
//! people's accounts, listed, made, renamed, given their members and
//! removed. Each runs the `group` command the console shows. The area is
//! `accounts`, the scope a token needs, since a group's members are
//! accounts.
//!
//! The list is the person's own: `group list --json` says only what the
//! group file says to everyone. The changes run as an administrator and
//! name the group file, which the journal compares before and after, and
//! have a probe, the list, that says whether the group they are about
//! changed. A removed group's number is retired in authd's state, which
//! admind's service does not see, so the group file and the list are what
//! the comparison reads.
//!
//! A member is a person's account, named as `accounts::check_name` takes
//! it. Whether an account exists, is a person's and is in too many groups
//! is authd's to say, with ACC-101 and ACC-113: the actions do not read
//! the accounts, and nothing here says whether an account is managed.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::accounts::NAME_PATTERN;
use super::{Action, Args, Bad, Examples, Field, Nothing, Runs, Tests, Undo};

/// The area of these actions: the scope a token needs, `accounts`.
const AREA: &str = "accounts";

/// The tests of these actions, which `lab/actions.toml` names.
const TESTS: Tests = Tests {
    checks: "admind::actions::groups::tests",
    route: "admin-accounts",
    same_as_command: "admin-accounts",
    browser: "web-console/accounts",
    ansible: "web-console/ansible",
};

/// A group's name field, for each action that takes one: the rule of
/// an account's name, which `group` applies to a group's too.
const NAME: Field = Field::text(
    "name",
    "The group's name, as group list shows it.",
    1,
    accounts::NAME_MAX,
    Some(NAME_PATTERN),
);

/// The new name of a renamed group.
const NEW: Field = Field::text(
    "new",
    "The name the group is given: the same rule as any group's name, and not one that a group or \
     an account has.",
    1,
    accounts::NAME_MAX,
    Some(NAME_PATTERN),
);

/// What a list of members matches: names with commas between them, each
/// as far as a pattern can say a name.
const MEMBERS_PATTERN: &str = "^[a-z_][a-z0-9_.-]*(,[a-z_][a-z0-9_.-]*)*$";

/// What a list of members matches when it may be empty.
const MEMBERS_OR_NONE_PATTERN: &str = "^([a-z_][a-z0-9_.-]*(,[a-z_][a-z0-9_.-]*)*)?$";

/// The members of a group made, who are none when the field is left out.
/// No list is longer than a line of the group file ([`accounts::LINE_MAX`]).
const MEMBERS_OF_NEW: Field = Field::text(
    "members",
    "The people's accounts that are the group's members, with commas between the names; none \
     when left out.",
    1,
    accounts::LINE_MAX,
    Some(MEMBERS_PATTERN),
);

/// The members a group is set to, which are none when the text is empty.
const MEMBERS: Field = Field::text(
    "members",
    "The people's accounts that are the group's members, with commas between the names; empty \
     for none. They replace the members the group has.",
    0,
    accounts::LINE_MAX,
    Some(MEMBERS_OR_NONE_PATTERN),
);

/// A group's name, which `accounts::check_name` takes.
fn check_name(field: &'static str, name: &str) -> Result<(), Bad> {
    accounts::check_name(name).map_err(|_| Bad {
        field,
        why: format!(
            "A group's name is 1 to {} lowercase letters, digits, _, - and ., starting with a \
             letter or _, and is not help. Nothing was done.",
            accounts::NAME_MAX
        ),
    })
}

/// A list of members: account names with commas between them, none
/// longer than a line of the group file. `empty` says whether no member
/// at all is a list.
fn check_members(members: &str, empty: bool) -> Result<(), Bad> {
    let named = if members.is_empty() {
        empty
    } else {
        members.split(',').all(|name| accounts::check_name(name).is_ok())
    };
    if named && members.len() <= accounts::LINE_MAX {
        return Ok(());
    }
    Err(Bad {
        field: "members",
        why: format!(
            "Members are account names with commas between them, at most {} characters in all. \
             Nothing was done.",
            accounts::LINE_MAX
        ),
    })
}

/// The group file, which every change writes.
fn group_files() -> Vec<String> {
    vec![accounts::GROUP.to_string()]
}

/// The command that reads what a change moves: the list of groups. It
/// runs as the person, who reads the group file as anyone does.
fn list_argv() -> Vec<String> {
    ["group", "list", "--json"].map(String::from).to_vec()
}

/// What `group list --json` says of the group `name`: its row as text, or
/// words for a list that has no such group, so that a change compares
/// before and after. None for output that is not the list.
fn picked(name: &str, output: &str) -> Option<String> {
    let list: Value = serde_json::from_str(output).ok()?;
    let row = list["groups"].as_array()?.iter().find(|row| row["name"] == name);
    Some(row.map_or_else(|| "no such group".to_string(), Value::to_string))
}

/// A group, by its name.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    pub name: String,
}

impl Args for Named {
    const FIELDS: &'static [Field] = &[NAME];

    fn check(&self) -> Result<(), Bad> {
        check_name("name", &self.name)
    }
}

/// `group list --json` as the person: the groups administrators made, and
/// who is in each.
pub struct List;

impl Action for List {
    const ID: &'static str = "accounts.groups";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/groups";
    const RUNS: Runs = Runs::AsThePerson;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "List the groups";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        list_argv()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// A group to make, and who is in it.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Added {
    pub name: String,
    /// Its members, with commas between their names; none when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<String>,
}

impl Args for Added {
    const FIELDS: &'static [Field] = &[NAME, MEMBERS_OF_NEW.optional()];

    fn check(&self) -> Result<(), Bad> {
        check_name("name", &self.name)?;
        if let Some(members) = &self.members {
            check_members(members, false)?;
        }
        Ok(())
    }
}

/// `group add [--members NAMES] NAME`: makes a group, with the lowest
/// number no account or group has had.
pub struct Add;

impl Action for Add {
    const ID: &'static str = "accounts.group-add";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/groups";
    const RUNS: Runs = Runs::AsAdministrator;
    const ERRORS: &'static [&'static str] = &["ACC-101", "ACC-111", "ACC-113"];
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Make a group";
    type Args = Added;

    fn argv(args: &Added) -> Vec<String> {
        let mut argv = vec!["group".to_string(), "add".to_string()];
        if let Some(members) = &args.members {
            argv.extend(["--members".to_string(), members.clone()]);
        }
        argv.push(args.name.clone());
        argv
    }

    fn subject(args: &Added) -> Option<String> {
        Some(args.name.clone())
    }

    fn files(_: &Added) -> Vec<String> {
        group_files()
    }

    fn probe(_: &Added) -> Option<Vec<String>> {
        Some(list_argv())
    }

    fn probed(args: &Added, output: &str) -> Option<String> {
        picked(&args.name, output)
    }

    fn examples() -> Examples<Added> {
        // The group has no member, since the public description shows the
        // first example, which names no account of any machine.
        Examples {
            good: vec![Added { name: "lab-group".into(), members: None }],
            bad: vec![
                json!({ "name": "" }),
                json!({ "name": "Lab Group" }),
                json!({ "name": "lab-group", "members": "" }),
                json!({ "name": "lab-group", "members": "lab-made," }),
                json!({ "members": "lab-made" }),
            ],
            undo: Some(Undo {
                action: "accounts.group-remove",
                args: json!({ "name": "lab-group" }),
            }),
        }
    }
}

/// `group remove --yes NAME`: takes a group away. Its number is never
/// given again, and files of the group keep it.
pub struct Remove;

impl Action for Remove {
    const ID: &'static str = "accounts.group-remove";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/groups/{name}/remove";
    const RUNS: Runs = Runs::AsAdministrator;
    const ERRORS: &'static [&'static str] = &["ACC-110", "ACC-112"];
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Remove a group";
    type Args = Named;

    fn argv(args: &Named) -> Vec<String> {
        ["group", "remove", "--yes", &args.name].map(String::from).to_vec()
    }

    fn subject(args: &Named) -> Option<String> {
        Some(args.name.clone())
    }

    fn files(_: &Named) -> Vec<String> {
        group_files()
    }

    fn probe(_: &Named) -> Option<Vec<String>> {
        Some(list_argv())
    }

    fn probed(args: &Named, output: &str) -> Option<String> {
        picked(&args.name, output)
    }

    fn examples() -> Examples<Named> {
        Examples {
            good: vec![Named { name: "lab-group".into() }],
            bad: vec![json!({ "name": "" }), json!({ "name": "a b" }), json!({ "all": true })],
            undo: Some(Undo { action: "accounts.group-add", args: json!({ "name": "lab-group" }) }),
        }
    }
}

/// A group to rename.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Renamed {
    pub name: String,
    /// The name it is given.
    pub new: String,
}

impl Args for Renamed {
    const FIELDS: &'static [Field] = &[NAME, NEW];

    fn check(&self) -> Result<(), Bad> {
        check_name("name", &self.name)?;
        check_name("new", &self.new)
    }
}

/// `group rename NAME NEW`: gives a group another name. It keeps its
/// number, so its files keep their group.
pub struct Rename;

impl Action for Rename {
    const ID: &'static str = "accounts.group-rename";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/groups/{name}/rename";
    const RUNS: Runs = Runs::AsAdministrator;
    const ERRORS: &'static [&'static str] = &["ACC-110", "ACC-111", "ACC-112"];
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Rename a group";
    type Args = Renamed;

    fn argv(args: &Renamed) -> Vec<String> {
        ["group", "rename", &args.name, &args.new].map(String::from).to_vec()
    }

    fn subject(args: &Renamed) -> Option<String> {
        Some(args.name.clone())
    }

    fn files(_: &Renamed) -> Vec<String> {
        group_files()
    }

    fn probe(_: &Renamed) -> Option<Vec<String>> {
        Some(list_argv())
    }

    fn probed(args: &Renamed, output: &str) -> Option<String> {
        picked(&args.name, output)
    }

    fn examples() -> Examples<Renamed> {
        Examples {
            good: vec![Renamed { name: "lab-group".into(), new: "lab-household".into() }],
            bad: vec![
                json!({ "name": "lab-group" }),
                json!({ "name": "lab-group", "new": "" }),
                json!({ "name": "lab-group", "new": "Lab Group" }),
                json!({ "name": "", "new": "lab-household" }),
            ],
            undo: Some(Undo {
                action: "accounts.group-rename",
                args: json!({ "name": "lab-household", "new": "lab-group" }),
            }),
        }
    }
}

/// A group, and the members it is to have.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Membership {
    pub name: String,
    /// Its members after the change, with commas between their names;
    /// empty for none.
    pub members: String,
}

impl Args for Membership {
    const FIELDS: &'static [Field] = &[NAME, MEMBERS];

    fn check(&self) -> Result<(), Bad> {
        check_name("name", &self.name)?;
        check_members(&self.members, true)
    }
}

/// `group members --set NAMES NAME`: sets who is in a group. A change
/// counts from each person's next sign-in.
pub struct Members;

impl Action for Members {
    const ID: &'static str = "accounts.group-members";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/groups/{name}/members";
    const RUNS: Runs = Runs::AsAdministrator;
    const ERRORS: &'static [&'static str] = &["ACC-101", "ACC-110", "ACC-112", "ACC-113"];
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Set a group's members";
    type Args = Membership;

    fn argv(args: &Membership) -> Vec<String> {
        ["group", "members", "--set", &args.members, &args.name].map(String::from).to_vec()
    }

    fn subject(args: &Membership) -> Option<String> {
        Some(args.name.clone())
    }

    fn files(_: &Membership) -> Vec<String> {
        group_files()
    }

    fn probe(_: &Membership) -> Option<Vec<String>> {
        Some(list_argv())
    }

    fn probed(args: &Membership, output: &str) -> Option<String> {
        picked(&args.name, output)
    }

    fn examples() -> Examples<Membership> {
        // `lab-made` is the account the boot test admin-accounts makes. No
        // machine has the group or the account until a test makes them,
        // and the public description shows this example, so it names no
        // account of the test authd.
        Examples {
            good: vec![Membership { name: "lab-group".into(), members: "lab-made".into() }],
            bad: vec![
                json!({ "name": "lab-group" }),
                json!({ "members": "lab-made" }),
                json!({ "name": "lab-group", "members": "lab-made,,lab-reader" }),
                json!({ "name": "lab-group", "members": "Lab Made" }),
                json!({ "name": "lab group", "members": "lab-made" }),
            ],
            undo: Some(Undo {
                action: "accounts.group-members",
                args: json!({ "name": "lab-group", "members": "" }),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{REGISTRY, Registered};
    use super::*;
    use crate::admind::errors::Kind;

    fn action(id: &str) -> &'static dyn Registered {
        *REGISTRY.iter().find(|action| action.id() == id).unwrap()
    }

    /// Why `id` refuses `args`: the kind, the field and the words.
    fn refused(id: &str, args: Value) -> (Kind, Option<&'static str>, String) {
        let failure = action(id).prepare(args).unwrap_err();
        (failure.kind, failure.field, failure.detail)
    }

    /// What `group list --json` prints.
    const LIST: &str = r#"{"groups": [
        {"name": "family", "number": 1003, "members": ["ann", "bob"]},
        {"name": "club", "number": 1004, "members": []}
    ]}"#;

    #[test]
    fn the_list_is_the_persons_and_reads_with_json() {
        let list = action("accounts.groups");
        assert_eq!(
            (list.changes(), list.runs(), list.path(), list.posts(), list.compares()),
            (false, Runs::AsThePerson, "/api/1/groups", false, false)
        );
        assert!(list.errors().is_empty());
        assert_eq!(list.prepare(json!({})).unwrap().argv, ["group", "list", "--json"]);
        assert_eq!(list.prepare(json!({ "all": true })).unwrap_err().kind, Kind::BadRequest);
    }

    #[test]
    fn the_changes_run_as_an_administrator_and_compare_the_group_file_and_the_list() {
        for (id, path, errors) in [
            ("accounts.group-add", "/api/1/groups", ["ACC-101", "ACC-111", "ACC-113"].as_slice()),
            (
                "accounts.group-remove",
                "/api/1/groups/{name}/remove",
                ["ACC-110", "ACC-112"].as_slice(),
            ),
            (
                "accounts.group-rename",
                "/api/1/groups/{name}/rename",
                ["ACC-110", "ACC-111", "ACC-112"].as_slice(),
            ),
            (
                "accounts.group-members",
                "/api/1/groups/{name}/members",
                ["ACC-101", "ACC-110", "ACC-112", "ACC-113"].as_slice(),
            ),
        ] {
            let change = action(id);
            assert_eq!(
                (change.changes(), change.runs(), change.path(), change.errors()),
                (true, Runs::AsAdministrator, path, errors),
                "{id}"
            );
            assert!(change.posts() && change.compares() && !change.long(), "{id}");
            let mut args = action(id).example_values().0.remove(0);
            args["name"] = json!("family");
            let prepared = change.prepare(args).unwrap();
            assert_eq!(prepared.files, ["/system/settings/group"], "{id}");
            assert_eq!(
                prepared.probe.as_deref(),
                Some(&["group", "list", "--json"].map(String::from)[..]),
                "{id}"
            );
            assert!(prepared.ansible.become_root && prepared.input.is_none(), "{id}");
        }
    }

    #[test]
    fn each_change_makes_the_command_the_console_shows() {
        let argv = |id: &str, args: Value| action(id).prepare(args).unwrap().argv;
        assert_eq!(
            argv("accounts.group-add", json!({ "name": "family", "members": "ann,bob" })),
            ["group", "add", "--members", "ann,bob", "family"]
        );
        assert_eq!(
            argv("accounts.group-add", json!({ "name": "family" })),
            ["group", "add", "family"]
        );
        assert_eq!(
            argv("accounts.group-remove", json!({ "name": "family" })),
            ["group", "remove", "--yes", "family"]
        );
        assert_eq!(
            argv("accounts.group-rename", json!({ "name": "family", "new": "household" })),
            ["group", "rename", "family", "household"]
        );
        assert_eq!(
            argv("accounts.group-members", json!({ "name": "family", "members": "ann,bob" })),
            ["group", "members", "--set", "ann,bob", "family"]
        );
        // No members is the empty text, which `--set` takes.
        assert_eq!(
            argv("accounts.group-members", json!({ "name": "family", "members": "" })),
            ["group", "members", "--set", "", "family"]
        );
    }

    #[test]
    fn a_group_s_name_is_the_rule_of_accounts() {
        let words = "A group's name is 1 to 32 lowercase letters, digits, _, - and ., starting \
                     with a letter or _, and is not help. Nothing was done.";
        for name in
            ["", "Family", "a b", "a/b", "1a", "-x", ".x", "a:b", "help", "a\n", &"a".repeat(33)]
        {
            let (kind, field, why) = refused("accounts.group-remove", json!({ "name": name }));
            assert_eq!(
                (kind, field, why.as_str()),
                (Kind::BadValue, Some("name"), words),
                "{name:?}"
            );
        }
        for name in ["family", "a", "_x", "a-b", "a.b", "a_1", "helper", &"a".repeat(32)] {
            assert!(action("accounts.group-remove").prepare(json!({ "name": name })).is_ok());
        }
        for id in ["accounts.group-add", "accounts.group-rename", "accounts.group-members"] {
            let mut args = action(id).example_values().0.remove(0);
            args["name"] = json!("../x");
            assert_eq!(refused(id, args).1, Some("name"), "{id}");
        }
        let rename = |new: &str| json!({ "name": "family", "new": new });
        for new in ["", "Household", "help", "a b"] {
            let (kind, field, why) = refused("accounts.group-rename", rename(new));
            assert_eq!(
                (kind, field, why.as_str()),
                (Kind::BadValue, Some("new"), words),
                "{new:?}"
            );
        }
        assert_eq!(refused("accounts.group-remove", json!({})).0, Kind::BadRequest);
    }

    #[test]
    fn members_are_account_names_with_commas_between_them() {
        let words = "Members are account names with commas between them, at most 510 characters \
                     in all. Nothing was done.";
        let new = |members: &str| json!({ "name": "family", "members": members });
        for id in ["accounts.group-add", "accounts.group-members"] {
            for bad in [",", "ann,", ",ann", "ann,,bob", "Ann", "ann bob", "ann;bob", "help", "a/b"]
            {
                let (kind, field, why) = refused(id, new(bad));
                assert_eq!((kind, field, why.as_str()), (Kind::BadValue, Some("members"), words));
            }
            for good in ["ann", "ann,bob", "a_b.c-d", "ann,ann"] {
                assert!(action(id).prepare(new(good)).is_ok(), "{id}: {good:?}");
            }
            // A list of a line's length fits, and one character more does not.
            let fits = vec!["a"; 255].join(",");
            assert_eq!(fits.len(), 509);
            assert!(action(id).prepare(new(&fits)).is_ok());
            let most = format!("{fits},b");
            assert_eq!(most.len(), 511);
            assert_eq!(refused(id, new(&most)).1, Some("members"), "{id}");
        }
        // No member at all is the empty group when members are set, and a
        // group made with none leaves the field out.
        assert!(action("accounts.group-members").prepare(new("")).is_ok());
        assert_eq!(refused("accounts.group-add", new("")).1, Some("members"));
        assert_eq!(
            refused("accounts.group-members", json!({ "name": "family" })).0,
            Kind::BadRequest
        );
    }

    #[test]
    fn a_change_is_compared_by_the_row_of_its_group() {
        let add = json!({ "name": "family" });
        let one = action("accounts.group-add");
        assert_eq!(
            one.probed(&add, LIST),
            Some(json!({"name": "family", "number": 1003, "members": ["ann", "bob"]}).to_string())
        );
        assert_eq!(
            one.probed(&json!({ "name": "other" }), LIST),
            Some("no such group".to_string())
        );
        assert_eq!(one.probed(&add, "not json"), None);
        assert_eq!(one.probed(&add, r#"{"users": []}"#), None);
        // A rename is read by the name the group has before it.
        let rename = json!({ "name": "club", "new": "society" });
        assert_eq!(
            action("accounts.group-rename").probed(&rename, LIST),
            Some(json!({"name": "club", "number": 1004, "members": []}).to_string())
        );
    }

    #[test]
    fn the_examples_make_a_group_and_put_it_back() {
        let (good, bad, undo) = action("accounts.group-add").example_values();
        // The first example is in the public description and names no account.
        assert_eq!(good, [json!({ "name": "lab-group" })]);
        assert_eq!(
            undo,
            Some(Undo { action: "accounts.group-remove", args: json!({ "name": "lab-group" }) })
        );
        assert!(!bad.is_empty());
        let (good, _, undo) = action("accounts.group-remove").example_values();
        assert_eq!(good, [json!({ "name": "lab-group" })]);
        assert_eq!(
            undo,
            Some(Undo { action: "accounts.group-add", args: json!({ "name": "lab-group" }) })
        );
        let (good, _, undo) = action("accounts.group-rename").example_values();
        assert_eq!(good, [json!({ "name": "lab-group", "new": "lab-household" })]);
        assert_eq!(
            undo,
            Some(Undo {
                action: "accounts.group-rename",
                args: json!({ "name": "lab-household", "new": "lab-group" })
            })
        );
        let (good, _, undo) = action("accounts.group-members").example_values();
        assert_eq!(good, [json!({ "name": "lab-group", "members": "lab-made" })]);
        assert_eq!(
            undo,
            Some(Undo {
                action: "accounts.group-members",
                args: json!({ "name": "lab-group", "members": "" })
            })
        );
        for id in [
            "accounts.groups",
            "accounts.group-add",
            "accounts.group-remove",
            "accounts.group-rename",
            "accounts.group-members",
        ] {
            for args in action(id).example_values().1 {
                assert!(action(id).prepare(args.clone()).is_err(), "{id}: {args}");
            }
        }
    }
}
