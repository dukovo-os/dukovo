// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Key server page (ADR 0983): key-server(8)'s status, and its commands
//! that turn it on and off and change its keys.
//!
//! All of it is an administrator's, since the command is root's and the
//! keys decide which disks open. An MCP client reads the status and may ask
//! for a change, which an administrator approves.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Action, Args, Bad, Examples, Field, Nothing, Runs, Tests};

/// The area of these actions: the page, and the scope a token needs.
pub(super) const AREA: &str = "key-server";

/// The most characters of a thumbprint: SHA-256's take 43.
const THUMBPRINT_MAX: usize = 64;

/// The tests of these actions, which `lab/actions.toml` names.
const TESTS: Tests = Tests {
    checks: "admind::actions::key_server::tests",
    route: "admin-actions",
    same_as_command: "admin-actions",
    browser: "web-console/actions",
    ansible: "web-console/ansible",
};

/// The words of `key-server` and then `words`.
fn key_server(words: &[&str]) -> Vec<String> {
    std::iter::once("key-server").chain(words.iter().copied()).map(String::from).collect()
}

/// `key-server status --json`.
pub struct Show;

impl Action for Show {
    const ID: &'static str = "key-server.show";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/key-server";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show the key server and its keys";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        key_server(&["status", "--json"])
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// Where the server is to listen.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct At {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<i64>,
}

impl Args for At {
    const FIELDS: &'static [Field] = &[Field::number(
        "port",
        "The port it listens on; left out, the one it has, 7500 at first.",
        1,
        65535,
    )
    .optional()];

    fn check(&self) -> Result<(), Bad> {
        match self.port {
            Some(port) if !(1..=65535).contains(&port) => Err(Bad {
                field: "port",
                why: "A port is a number from 1 to 65535. Nothing was changed.".into(),
            }),
            _ => Ok(()),
        }
    }
}

/// `key-server on [--port N]`.
pub struct On;

impl Action for On {
    const ID: &'static str = "key-server.on";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/key-server/on";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Turn the key server on";
    type Args = At;

    fn argv(args: &At) -> Vec<String> {
        let mut argv = key_server(&["on"]);
        if let Some(port) = args.port {
            argv.extend(["--port".into(), port.to_string()]);
        }
        argv
    }

    fn examples() -> Examples<At> {
        Examples {
            good: vec![At { port: None }, At { port: Some(7500) }],
            bad: vec![json!({ "port": 0 }), json!({ "port": 65536 }), json!({ "port": "x" })],
            undo: None,
        }
    }
}

/// `key-server off`.
pub struct Off;

impl Action for Off {
    const ID: &'static str = "key-server.off";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/key-server/off";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Turn the key server off";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        key_server(&["off"])
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// `key-server rotate`.
pub struct Rotate;

impl Action for Rotate {
    const ID: &'static str = "key-server.rotate";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/key-server/rotate";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Make new keys for the key server";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        key_server(&["rotate"])
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// An old key, by its thumbprint.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OldKey {
    pub thumbprint: String,
}

impl Args for OldKey {
    const FIELDS: &'static [Field] = &[Field::text(
        "thumbprint",
        "The thumbprint of the old key, as the status lists it.",
        1,
        THUMBPRINT_MAX,
        Some("^[A-Za-z0-9_-]+$"),
    )];

    fn check(&self) -> Result<(), Bad> {
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
        let length = (1..=THUMBPRINT_MAX).contains(&self.thumbprint.len());
        if length && self.thumbprint.bytes().all(plain) {
            Ok(())
        } else {
            Err(Bad {
                field: "thumbprint",
                why: "That is no thumbprint: copy it from the key's line. Nothing was removed."
                    .into(),
            })
        }
    }
}

/// `key-server forget THUMBPRINT`.
pub struct Forget;

impl Action for Forget {
    const ID: &'static str = "key-server.forget";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/key-server/forget";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Remove an old key of the key server";
    type Args = OldKey;

    fn argv(args: &OldKey) -> Vec<String> {
        // A thumbprint may begin with a dash.
        key_server(&["forget", "--", &args.thumbprint])
    }

    fn subject(args: &OldKey) -> Option<String> {
        Some(args.thumbprint.clone())
    }

    fn examples() -> Examples<OldKey> {
        let thumbprint = "kWwirxc5PhkFIH0yE28nc-EvjDpRxnKNxv0_Ah6BAfU".into();
        Examples {
            good: vec![OldKey { thumbprint }],
            bad: vec![json!({}), json!({ "thumbprint": "" }), json!({ "thumbprint": "a b" })],
            undo: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{REGISTRY, Registered};
    use super::*;

    fn action(id: &str) -> &'static dyn Registered {
        *REGISTRY.iter().find(|action| action.id() == id).unwrap()
    }

    #[test]
    fn the_commands_words_are_made_of_the_arguments() {
        let argv = |id: &str, args| action(id).prepare(args).unwrap().argv;
        assert_eq!(argv("key-server.on", json!({})), ["key-server", "on"]);
        assert_eq!(argv("key-server.on", json!({ "port": 80 }))[2..], ["--port", "80"]);
        let forgot = argv("key-server.forget", json!({ "thumbprint": "-a_B" }));
        assert_eq!(forgot, ["key-server", "forget", "--", "-a_B"]);
    }

    #[test]
    fn every_one_is_an_administrators() {
        let all: Vec<_> = REGISTRY.iter().filter(|action| action.area() == AREA).collect();
        assert_eq!(all.len(), 5);
        assert!(all.iter().all(|one| one.runs() == Runs::AsAdministrator));
    }
}
