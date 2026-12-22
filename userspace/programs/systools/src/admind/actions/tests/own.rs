// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Actions for the tests alone that run a person's own commands in their
//! session, and those whose command says whether it changed anything
//! (ADR 1150).

use serde_json::json;

use super::super::lab::Seconds;
use super::super::{Action, Entry, Examples, Registered, Runs, Tests, show};
use super::{LIST, Named, TESTS};

/// A person's own change, whose command answers `changed`.
struct Own;

impl Action for Own {
    const ID: &'static str = "own.set";
    const AREA: &'static str = "containers";
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/own/{name}/set";
    const RUNS: Runs = Runs::InSession;
    const CHANGED_FROM_ANSWER: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Set a container of yours";
    type Args = Named;

    fn argv(args: &Named) -> Vec<String> {
        vec!["lab-own".into(), args.name.clone(), "--json".into()]
    }

    fn examples() -> Examples<Named> {
        Examples {
            good: vec![Named { name: "web".into(), wait: None }],
            bad: vec![json!({ "name": "-web" })],
            undo: None,
        }
    }
}

/// A person's own long change.
struct OwnLong;

impl Action for OwnLong {
    const ID: &'static str = "own.long";
    const AREA: &'static str = "containers";
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/own/long";
    const RUNS: Runs = Runs::InSession;
    const LONG: bool = true;
    const CHANGED_FROM_ANSWER: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Run a container of yours";
    type Args = Seconds;

    fn argv(args: &Seconds) -> Vec<String> {
        vec!["admin".into(), "lab-steps".into(), args.get().to_string()]
    }

    fn examples() -> Examples<Seconds> {
        Examples {
            good: vec![Seconds { seconds: Some(1) }],
            bad: vec![json!({ "seconds": 0 })],
            undo: None,
        }
    }
}

/// An administrator's private change.
struct Private;

impl Action for Private {
    const ID: &'static str = "own.private";
    const AREA: &'static str = "containers-machine";
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/own/{name}/private";
    const RUNS: Runs = Runs::AsAdministrator;
    const PRIVATE: bool = true;
    const CHANGED_FROM_ANSWER: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Set a container of the machine's";
    type Args = Named;

    fn argv(args: &Named) -> Vec<String> {
        vec!["lab-own".into(), args.name.clone(), "--json".into()]
    }

    fn examples() -> Examples<Named> {
        Examples {
            good: vec![Named { name: "web".into(), wait: None }],
            bad: vec![json!({ "name": "-web" })],
            undo: None,
        }
    }
}

static SET: Entry<Own> = Entry::new();
static LONG: Entry<OwnLong> = Entry::new();
static PRIVATE: Entry<Private> = Entry::new();

/// The three, and a read of no one's.
pub static OWN: &[&dyn Registered] = &[&SET, &LONG, &PRIVATE, &LIST];

#[test]
fn what_runs_in_a_session_is_private_and_shows_no_elevate() {
    let runs: Vec<(&str, bool, bool)> = OWN
        .iter()
        .map(|action| (action.id(), action.private(), action.changed_from_answer()))
        .collect();
    assert_eq!(
        runs,
        [
            ("own.set", true, true),
            ("own.long", true, true),
            ("own.private", true, true),
            ("lab.list", false, false)
        ]
    );
    assert!(OWN[..3].iter().all(|action| action.compares()));
    let own = OWN[0].prepare(json!({ "name": "web" })).unwrap();
    assert_eq!(show::command(&own), "lab-own web --json");
    assert!(!own.ansible.become_root);
    let machine = OWN[2].prepare(json!({ "name": "web" })).unwrap();
    assert_eq!(show::command(&machine), "elevate lab-own web --json");
    assert!(machine.ansible.become_root);
}
