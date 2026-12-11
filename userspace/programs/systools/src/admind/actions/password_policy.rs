// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The password policy's actions (ADR 1116): the policy read, and turned
//! on, set or off. Each runs the `user policy` command the console shows.
//! The area is `accounts`, the scope a token needs.
//!
//! The policy is the person's to read: `user policy --json` says only what
//! the policy file says, which anyone reads. The change runs as an
//! administrator, names that file, which the journal compares before and
//! after, and has the read as its probe. A policy that is on has a least
//! length and says whether common passwords and passwords that hold the
//! account's name are refused; one that is off has none of them.

use accounts::policy;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Action, Args, Bad, Examples, Field, Nothing, Runs, Tests, Undo};

/// The area of these actions: the scope a token needs, `accounts`.
const AREA: &str = "accounts";

/// The tests of these actions, which `lab/actions.toml` names.
const TESTS: Tests = Tests {
    checks: "admind::actions::password_policy::tests",
    route: "admin-accounts",
    same_as_command: "admin-accounts",
    browser: "web-console/accounts",
    ansible: "web-console/ansible",
};

/// The fewest characters a policy may ask for, as `accounts::policy::LEAST`
/// starts: a test holds the two to it.
const LEAST_MIN: i64 = 8;

/// The most characters a policy may ask for, as `accounts::policy::LEAST` ends.
const LEAST_MAX: i64 = 64;

/// The command that reads the policy, which is also the change's probe.
fn show_argv() -> Vec<String> {
    ["user", "policy", "--json"].map(String::from).to_vec()
}

/// `user policy --json`: whether the password policy is on, and what it
/// asks when it is.
pub struct Show;

impl Action for Show {
    const ID: &'static str = "accounts.password-policy";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/password-policy";
    const RUNS: Runs = Runs::AsThePerson;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show the password policy";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        show_argv()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// What the policy is to be.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Whether the policy is on.
    pub on: bool,
    /// The fewest characters a password has, from 8 to 64: 15 when left
    /// out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub least: Option<i64>,
    /// Whether common passwords are refused: they are when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub common: Option<bool>,
    /// Whether passwords that hold the account's name are refused: they
    /// are when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<bool>,
}

impl Args for Policy {
    const FIELDS: &'static [Field] = &[
        Field::flag("on", "Whether the password policy is on."),
        Field::number(
            "least",
            "The fewest characters a password has, from 8 to 64. Left out, 15. Only with on.",
            LEAST_MIN,
            LEAST_MAX,
        )
        .optional(),
        Field::flag(
            "common",
            "Whether common passwords are refused. Left out, they are. Only with on.",
        )
        .optional(),
        Field::flag(
            "name",
            "Whether passwords that hold the account's name are refused. Left out, they are. \
             Only with on.",
        )
        .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        if let Some(least) = self.least
            && !(LEAST_MIN..=LEAST_MAX).contains(&least)
        {
            return Err(Bad {
                field: "least",
                why: format!(
                    "A password's least length is a whole number from {LEAST_MIN} to \
                     {LEAST_MAX}. Nothing was changed."
                ),
            });
        }
        if !self.on {
            let given = [
                ("least", self.least.is_some()),
                ("common", self.common.is_some()),
                ("name", self.name.is_some()),
            ];
            if let Some((field, _)) = given.into_iter().find(|(_, given)| *given) {
                return Err(Bad {
                    field,
                    why: format!("A policy that is off has no {field}. Nothing was changed."),
                });
            }
        }
        Ok(())
    }
}

/// `user policy on [--least N] [--allow-common] [--allow-name]` or `user
/// policy off`: turns the password policy on, as the fields say, or off.
pub struct Set;

impl Action for Set {
    const ID: &'static str = "accounts.password-policy-set";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/password-policy";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Set the password policy";
    type Args = Policy;

    fn argv(args: &Policy) -> Vec<String> {
        let mut argv = ["user", "policy"].map(String::from).to_vec();
        if !args.on {
            argv.push("off".into());
            return argv;
        }
        argv.push("on".into());
        if let Some(least) = args.least {
            argv.extend(["--least".to_string(), least.to_string()]);
        }
        if args.common == Some(false) {
            argv.push("--allow-common".into());
        }
        if args.name == Some(false) {
            argv.push("--allow-name".into());
        }
        argv
    }

    fn files(_: &Policy) -> Vec<String> {
        vec![policy::POLICY.to_string()]
    }

    fn probe(_: &Policy) -> Option<Vec<String>> {
        Some(show_argv())
    }

    fn examples() -> Examples<Policy> {
        Examples {
            good: vec![Policy { on: true, least: Some(12), common: Some(true), name: None }],
            bad: vec![
                json!({}),
                json!({ "on": "yes" }),
                json!({ "on": true, "least": 7 }),
                json!({ "on": true, "least": 65 }),
                json!({ "on": true, "least": "long" }),
                json!({ "on": false, "least": 12 }),
                json!({ "on": false, "common": true }),
            ],
            undo: Some(Undo {
                action: "accounts.password-policy-set",
                args: json!({ "on": false }),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{REGISTRY, Registered};
    use super::*;
    use crate::admind::errors::Kind;
    use serde_json::Value;

    fn action(id: &str) -> &'static dyn Registered {
        *REGISTRY.iter().find(|action| action.id() == id).unwrap()
    }

    /// Why `id` refuses `args`: the kind, the field and the words.
    fn refused(args: Value) -> (Kind, Option<&'static str>, String) {
        let failure = action("accounts.password-policy-set").prepare(args).unwrap_err();
        (failure.kind, failure.field, failure.detail)
    }

    fn argv(args: Value) -> Vec<String> {
        action("accounts.password-policy-set").prepare(args).unwrap().argv
    }

    #[test]
    fn the_policy_is_the_persons_to_read_with_json() {
        let show = action("accounts.password-policy");
        assert_eq!(
            (show.changes(), show.runs(), show.path(), show.posts(), show.compares()),
            (false, Runs::AsThePerson, "/api/1/password-policy", false, false)
        );
        assert!(show.errors().is_empty());
        assert_eq!(show.prepare(json!({})).unwrap().argv, ["user", "policy", "--json"]);
        assert_eq!(show.prepare(json!({ "all": true })).unwrap_err().kind, Kind::BadRequest);
    }

    #[test]
    fn the_change_runs_as_an_administrator_and_compares_the_policy_file_and_the_read() {
        let set = action("accounts.password-policy-set");
        assert_eq!(
            (set.changes(), set.runs(), set.path(), set.posts(), set.compares(), set.long()),
            (true, Runs::AsAdministrator, "/api/1/password-policy", true, true, false)
        );
        let prepared = set.prepare(json!({ "on": true })).unwrap();
        assert_eq!(prepared.files, ["/system/settings/password-policy"]);
        assert_eq!(
            prepared.probe.as_deref(),
            Some(&["user", "policy", "--json"].map(String::from)[..])
        );
        assert!(prepared.ansible.become_root && prepared.input.is_none());
    }

    #[test]
    fn it_turns_the_policy_on_as_the_fields_say_and_off_with_none() {
        let words = |words: &[&str]| words.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert_eq!(argv(json!({ "on": true })), words(&["user", "policy", "on"]));
        assert_eq!(argv(json!({ "on": false })), words(&["user", "policy", "off"]));
        assert_eq!(
            argv(json!({ "on": true, "least": 20, "common": false, "name": false })),
            words(&["user", "policy", "on", "--least", "20", "--allow-common", "--allow-name"])
        );
        // Refusing is what the command does without a flag.
        assert_eq!(
            argv(json!({ "on": true, "least": 8, "common": true, "name": true })),
            words(&["user", "policy", "on", "--least", "8"])
        );
        assert_eq!(
            argv(json!({ "on": true, "name": false })),
            words(&["user", "policy", "on", "--allow-name"])
        );
    }

    #[test]
    fn the_least_length_is_the_range_the_command_takes() {
        assert_eq!(LEAST_MIN, i64::try_from(*policy::LEAST.start()).unwrap());
        assert_eq!(LEAST_MAX, i64::try_from(*policy::LEAST.end()).unwrap());
    }

    #[test]
    fn the_least_length_is_from_8_to_64() {
        for least in [8, 15, 64] {
            assert!(
                action("accounts.password-policy-set")
                    .prepare(json!({ "on": true, "least": least }))
                    .is_ok(),
                "{least}"
            );
        }
        let words = "A password's least length is a whole number from 8 to 64. Nothing was \
                     changed.";
        for least in [7, 65, 0, -8] {
            let (kind, field, why) = refused(json!({ "on": true, "least": least }));
            assert_eq!((kind, field, why.as_str()), (Kind::BadValue, Some("least"), words));
        }
        for wrong in [json!("15"), json!(15.5), json!(true)] {
            assert_eq!(refused(json!({ "on": true, "least": wrong })).0, Kind::BadRequest);
        }
    }

    #[test]
    fn a_policy_that_is_off_takes_no_other_field_and_the_switch_is_needed() {
        for (field, value) in
            [("least", json!(12)), ("common", json!(true)), ("name", json!(false))]
        {
            let mut args = json!({ "on": false });
            args[field] = value;
            let (kind, named, why) = refused(args);
            assert_eq!((kind, named), (Kind::BadValue, Some(field)));
            assert_eq!(why, format!("A policy that is off has no {field}. Nothing was changed."));
        }
        assert_eq!(refused(json!({})).0, Kind::BadRequest);
        assert_eq!(refused(json!({ "on": "yes" })).0, Kind::BadRequest);
        assert_eq!(refused(json!({ "on": true, "more": 1 })).0, Kind::BadRequest);
    }

    #[test]
    fn the_examples_are_the_ones_the_registry_holds_and_the_undo_turns_it_off() {
        let (good, bad, undo) = action("accounts.password-policy-set").example_values();
        assert_eq!(good, [json!({ "on": true, "least": 12, "common": true })]);
        assert_eq!(
            undo,
            Some(Undo { action: "accounts.password-policy-set", args: json!({ "on": false }) })
        );
        for args in bad {
            assert!(
                action("accounts.password-policy-set").prepare(args.clone()).is_err(),
                "{args}"
            );
        }
        assert!(action("accounts.password-policy-set").prepare(good[0].clone()).is_ok());
    }
}
