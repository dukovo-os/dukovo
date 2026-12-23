// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Hardware page's actions on anonymous hardware profiles (ADR 0750):
//! the list of what this machine shared and whether there is a reason to
//! ask for a profile, the draft reportd keeps, the choice of what is in it,
//! its send, the text of one that was sent, and its deletion. The area is
//! `hardware`.
//!
//! Every action is `hardware share` run as the person, as at a terminal.
//! reportd knows who asks from the kernel and answers administrators alone,
//! so an action runs as the person, and a locked console needs no unlock
//! for it.
//!
//! `hardware.profile-draft`, `hardware.profile-change` and
//! `hardware.profile-text` print a list of this machine's parts: each is a
//! `POST` that answers a secret ([`Action::SECRET_ANSWER`]), never a task
//! and never kept, so no AI client is offered them either. The page sends
//! the choice, never text, and a send names the draft and the SHA-256 of
//! the text the person read.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::reports::{check_draft, check_sha256};
use super::trial::refusal;
use super::{Action, Args, Bad, Examples, Field, Nothing, Runs, Tests};

/// The area of these actions, which is the Hardware page's.
const AREA: &str = "hardware";

/// The tests of these actions, which `lab/actions.toml` names.
const TESTS: Tests = Tests {
    checks: "admind::actions::hardware_profiles::tests",
    route: "admin-hardware",
    same_as_command: "admin-hardware",
    browser: "web-console/hardware",
    ansible: "web-console/ansible",
};

/// What a list of part numbers is made of: numbers from 1 with a comma
/// between them, each short enough to fit 32 bits. None at all is an empty
/// string.
const NUMBERS_PATTERN: &str = "^([1-9][0-9]{0,8}(,[1-9][0-9]{0,8})*)?$";

/// The most characters of a list of part numbers: every part a draft can
/// have, several times over.
const NUMBERS_MAX: usize = 4096;

/// The fewest and the most hex digits that name a profile.
const PROFILE_MIN: usize = 8;
const PROFILE_MAX: usize = 32;

/// What a profile's ID, or the start of one, is made of.
const PROFILE_PATTERN: &str = "^[0-9a-f]{8,32}$";

/// Whether `list` is a list of part numbers, or none.
fn is_numbers(list: &str) -> bool {
    list.is_empty()
        || list.len() <= NUMBERS_MAX
            && list.split(',').all(|word| {
                (1..=9).contains(&word.len())
                    && !word.starts_with('0')
                    && word.bytes().all(|b| b.is_ascii_digit())
            })
}

/// Checks `list`, the part numbers of the field `field`.
fn check_numbers(field: &'static str, list: Option<&str>) -> Result<(), Bad> {
    if list.is_none_or(is_numbers) {
        return Ok(());
    }
    let why = "Parts are named by their numbers, with a comma between them, such as 2,5";
    Err(Bad { field, why: refusal(why) })
}

/// `hardware share list --json`: the profiles that were sent and those that
/// wait, whether report.toml lets any be sent, and whether there is a
/// reason to ask for one.
pub struct Profiles;

impl Action for Profiles {
    const ID: &'static str = "hardware.profiles";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/hardware/profiles";
    const RUNS: Runs = Runs::AsThePerson;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "List the hardware profiles";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["hardware", "share", "list", "--json"].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        nothing()
    }
}

/// What the actions that take nothing are tried with: any argument is
/// refused.
fn nothing() -> Examples<Nothing> {
    Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
}

/// `hardware share draft --json`: reportd reads the machine into a profile,
/// with every part in it, and keeps it for the person.
pub struct Draft;

impl Action for Draft {
    const ID: &'static str = "hardware.profile-draft";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/hardware/profiles/drafts";
    const RUNS: Runs = Runs::AsThePerson;
    const ERRORS: &'static [&'static str] = &["RPT-107"];
    const SECRET_ANSWER: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Draft a hardware profile";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["hardware", "share", "draft", "--json"].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        nothing()
    }
}

/// A kept draft and the whole of what the person chose for it.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    /// The kept draft's ID, which the address gives.
    pub draft: String,
    /// The SHA-256 of the text the person read.
    pub sha256: String,
    /// The numbers of the parts that are not sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leave_out: Option<String>,
    /// The numbers of the devices marked as having problems.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problems: Option<String>,
}

/// The fields that name the kept draft and the text that was read.
const DRAFT_FIELD: Field = Field::text(
    "draft",
    "The kept draft's ID, as hardware.profile-draft gave it.",
    32,
    32,
    Some("^[0-9a-f]{32}$"),
);
const SHA256_FIELD: Field = Field::text(
    "sha256",
    "The SHA-256 of the text the person read, as hardware.profile-draft gave it.",
    64,
    64,
    Some("^[0-9a-f]{64}$"),
);

impl Args for Choice {
    const FIELDS: &'static [Field] = &[
        DRAFT_FIELD,
        SHA256_FIELD,
        Field::text(
            "leave_out",
            "The numbers of the parts that are not sent, with commas: the whole list each time.",
            0,
            NUMBERS_MAX,
            Some(NUMBERS_PATTERN),
        )
        .optional(),
        Field::text(
            "problems",
            "The numbers of the devices that have problems, with commas: the whole list each time.",
            0,
            NUMBERS_MAX,
            Some(NUMBERS_PATTERN),
        )
        .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        check_draft(&self.draft)?;
        check_sha256(&self.sha256)?;
        check_numbers("leave_out", self.leave_out.as_deref())?;
        check_numbers("problems", self.problems.as_deref())
    }
}

/// `hardware share change DRAFT --sha256 HEX [--leave-out N,...]
/// [--problems N,...] --json`: makes the draft again of what the choice
/// leaves in it. reportd refuses a number that is no part of it.
pub struct Change;

impl Action for Change {
    const ID: &'static str = "hardware.profile-change";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/hardware/profiles/drafts/{draft}/choice";
    const RUNS: Runs = Runs::AsThePerson;
    const ERRORS: &'static [&'static str] = &["RPT-101", "RPT-102", "RPT-107"];
    const SECRET_ANSWER: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Choose what a hardware profile holds";
    type Args = Choice;

    fn argv(args: &Choice) -> Vec<String> {
        let mut argv =
            ["hardware", "share", "change", args.draft.as_str(), "--sha256", args.sha256.as_str()]
                .map(String::from)
                .to_vec();
        for (option, list) in [("--leave-out", &args.leave_out), ("--problems", &args.problems)] {
            if let Some(list) = list.as_ref().filter(|list| !list.is_empty()) {
                argv.extend([option.to_string(), list.clone()]);
            }
        }
        argv.push("--json".into());
        argv
    }

    fn examples() -> Examples<Choice> {
        let one = |leave_out: Option<&str>, problems: Option<&str>| Choice {
            draft: "0123456789abcdef0123456789abcdef".into(),
            sha256: "ab".repeat(32),
            leave_out: leave_out.map(str::to_string),
            problems: problems.map(str::to_string),
        };
        let bad = |field: &str, value: &str| {
            let mut args = json!({
                "draft": "0123456789abcdef0123456789abcdef",
                "sha256": "ab".repeat(32),
            });
            args[field] = json!(value);
            args
        };
        Examples {
            good: vec![
                one(Some("2,5"), Some("3")),
                one(Some("1"), None),
                one(Some(""), Some("")),
                one(None, None),
            ],
            bad: vec![
                json!({ "draft": "x" }),
                bad("leave_out", "0"),
                bad("leave_out", "1,,2"),
                bad("leave_out", "1 2"),
                bad("problems", "-1"),
                bad("problems", "1,"),
                bad("problems", "1234567890"),
                bad("text", "x"),
            ],
            undo: None,
        }
    }
}

/// A kept draft, to send as the person read it.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Sending {
    /// The kept draft's ID.
    pub draft: String,
    /// The SHA-256 of the text the person read.
    pub sha256: String,
}

impl Args for Sending {
    const FIELDS: &'static [Field] = &[DRAFT_FIELD, SHA256_FIELD];

    fn check(&self) -> Result<(), Bad> {
        check_draft(&self.draft)?;
        check_sha256(&self.sha256)
    }
}

/// `hardware share send DRAFT --sha256 HEX --json`: sends the kept draft,
/// exactly as the person read it, or queues it when the reports server
/// cannot be reached. The line it prints says which.
pub struct Send;

impl Action for Send {
    const ID: &'static str = "hardware.profile-send";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/profiles/drafts/{draft}/send";
    const RUNS: Runs = Runs::AsThePerson;
    const PRIVATE: bool = true;
    const ERRORS: &'static [&'static str] = &["RPT-101", "RPT-102", "RPT-106", "RPT-107"];
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Send a hardware profile";
    type Args = Sending;

    fn argv(args: &Sending) -> Vec<String> {
        ["hardware", "share", "send", &args.draft, "--sha256", &args.sha256, "--json"]
            .map(String::from)
            .to_vec()
    }

    fn examples() -> Examples<Sending> {
        let draft = "0123456789abcdef0123456789abcdef";
        Examples {
            good: vec![Sending { draft: draft.into(), sha256: "ab".repeat(32) }],
            bad: vec![
                json!({ "draft": "x" }),
                json!({ "draft": draft }),
                json!({ "draft": draft, "sha256": "AB".repeat(32) }),
                json!({ "draft": draft, "sha256": "ab".repeat(32), "text": "x" }),
            ],
            undo: None,
        }
    }
}

/// A profile that was sent, or waits, by the ID the address gives.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    /// Its ID, or its first digits, at least 8.
    pub profile: String,
}

impl Args for Named {
    const FIELDS: &'static [Field] = &[Field::text(
        "profile",
        "The ID of a profile that was sent or waits, or its first 8 digits.",
        PROFILE_MIN,
        PROFILE_MAX,
        Some(PROFILE_PATTERN),
    )];

    fn check(&self) -> Result<(), Bad> {
        let digits = self.profile.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if digits && (PROFILE_MIN..=PROFILE_MAX).contains(&self.profile.len()) {
            return Ok(());
        }
        let why = "A profile's ID is at least 8 hex digits of it, in lower case";
        Err(Bad { field: "profile", why: refusal(why) })
    }
}

/// What the actions that name a profile are tried with.
fn named() -> Examples<Named> {
    let one = |profile: &str| Named { profile: profile.into() };
    Examples {
        good: vec![one("4f3a9c0e"), one("4f3a9c0e5b1d4c2a9e8f7a6b5c4d3e2f")],
        bad: vec![
            json!({}),
            json!({ "profile": "4f3a9c0" }),
            json!({ "profile": "4F3A9C0E" }),
            json!({ "profile": "../sent/x" }),
            json!({ "profile": "4".repeat(33) }),
        ],
        undo: None,
    }
}

/// `hardware share text ID`: the exact text of a profile that was sent or
/// waits, which is shown to the one who asked.
pub struct Text;

impl Action for Text {
    const ID: &'static str = "hardware.profile-text";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/hardware/profiles/{profile}/text";
    const RUNS: Runs = Runs::AsThePerson;
    const SECRET_ANSWER: bool = true;
    const TEXT_ANSWER: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show the text of a hardware profile";
    type Args = Named;

    fn argv(args: &Named) -> Vec<String> {
        ["hardware", "share", "text", &args.profile].map(String::from).to_vec()
    }

    fn subject(args: &Named) -> Option<String> {
        Some(args.profile.clone())
    }

    fn examples() -> Examples<Named> {
        named()
    }
}

/// `hardware share delete ID`: deletes a profile from the reports server,
/// or takes one that waits out of the queue. There is no undo: the key that
/// deletes it goes with it.
pub struct Delete;

impl Action for Delete {
    const ID: &'static str = "hardware.profile-delete";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/profiles/{profile}/delete";
    const RUNS: Runs = Runs::AsThePerson;
    const PRIVATE: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Delete a hardware profile";
    type Args = Named;

    fn argv(args: &Named) -> Vec<String> {
        ["hardware", "share", "delete", &args.profile].map(String::from).to_vec()
    }

    fn subject(args: &Named) -> Option<String> {
        Some(args.profile.clone())
    }

    fn examples() -> Examples<Named> {
        named()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::super::{Caller, REGISTRY, Registered, authorize};
    use super::*;
    use crate::admind::errors::Kind;
    use crate::admind::mcp::offer::{Never, offer};
    use crate::admind::run::{Ran, answer};
    use crate::admind::scopes::Scopes;

    const DRAFT: &str = "0123456789abcdef0123456789abcdef";

    fn sha256() -> String {
        "ab".repeat(32)
    }

    /// The registered action `id`.
    fn action(id: &str) -> &'static dyn Registered {
        *REGISTRY.iter().find(|action| action.id() == id).unwrap()
    }

    /// The command `id` makes for `args`.
    fn argv(id: &str, args: Value) -> Vec<String> {
        action(id).prepare(args).unwrap().argv
    }

    /// Why `id` refuses `args`: the kind, the field and the words.
    fn refused(id: &str, args: Value) -> (Kind, Option<&'static str>, String) {
        let failure = action(id).prepare(args).unwrap_err();
        (failure.kind, failure.field, failure.detail)
    }

    #[test]
    fn each_action_has_its_address_its_method_and_its_command() {
        let sent = json!({ "draft": DRAFT, "sha256": sha256() });
        let named = json!({ "profile": "4f3a9c0e" });
        let change = format!("hardware share change {DRAFT} --sha256 {} --json", sha256());
        let send = format!("hardware share send {DRAFT} --sha256 {} --json", sha256());
        let drafts = "/api/1/hardware/profiles/drafts";
        for (id, path, changes, posts, args, command) in [
            (
                "hardware.profiles",
                "/api/1/hardware/profiles".to_string(),
                false,
                false,
                json!({}),
                "hardware share list --json".to_string(),
            ),
            (
                "hardware.profile-draft",
                drafts.to_string(),
                false,
                true,
                json!({}),
                "hardware share draft --json".to_string(),
            ),
            (
                "hardware.profile-change",
                format!("{drafts}/{{draft}}/choice"),
                false,
                true,
                sent.clone(),
                change,
            ),
            ("hardware.profile-send", format!("{drafts}/{{draft}}/send"), true, true, sent, send),
            (
                "hardware.profile-text",
                "/api/1/hardware/profiles/{profile}/text".to_string(),
                false,
                true,
                named.clone(),
                "hardware share text 4f3a9c0e".to_string(),
            ),
            (
                "hardware.profile-delete",
                "/api/1/hardware/profiles/{profile}/delete".to_string(),
                true,
                true,
                named,
                "hardware share delete 4f3a9c0e".to_string(),
            ),
        ] {
            let found = action(id);
            assert_eq!(found.path(), path, "{id}");
            assert_eq!(found.changes(), changes, "{id}");
            assert_eq!(found.posts(), posts, "{id}");
            assert_eq!(found.area(), "hardware", "{id}");
            assert_eq!(found.runs(), Runs::AsThePerson, "{id}");
            assert_eq!(argv(id, args).join(" "), command, "{id}");
            assert_eq!(found.tests().checks, "admind::actions::hardware_profiles::tests", "{id}");
        }
    }

    #[test]
    fn a_choice_is_given_whole_and_an_empty_one_is_no_option() {
        let choice = |leave_out: Value, problems: Value| {
            argv(
                "hardware.profile-change",
                json!({ "draft": DRAFT, "sha256": sha256(), "leave_out": leave_out, "problems": problems }),
            )[6..]
                .join(" ")
        };
        assert_eq!(choice(json!("2,5"), json!("3")), "--leave-out 2,5 --problems 3 --json");
        assert_eq!(choice(json!(""), json!("")), "--json");
        assert_eq!(choice(json!(null), json!("10")), "--problems 10 --json");
    }

    #[test]
    fn what_is_no_number_no_draft_and_no_id_is_refused_under_its_field() {
        let args = json!({ "draft": DRAFT, "sha256": sha256(), "leave_out": "1;2" });
        let (kind, field, why) = refused("hardware.profile-change", args);
        assert_eq!((kind, field), (Kind::BadValue, Some("leave_out")));
        assert!(why.contains("such as 2,5"), "{why}");
        for id in ["hardware.profile-change", "hardware.profile-send"] {
            let args = json!({ "draft": "../x", "sha256": sha256() });
            assert_eq!(refused(id, args).1, Some("draft"));
            let args = json!({ "draft": DRAFT, "sha256": "x" });
            assert_eq!(refused(id, args).1, Some("sha256"));
        }
        for id in ["hardware.profile-text", "hardware.profile-delete"] {
            assert_eq!(refused(id, json!({ "profile": "4f3a9c0e-" })).1, Some("profile"), "{id}");
        }
    }

    #[test]
    fn the_refusals_of_reportd_keep_their_ids() {
        for (id, errors) in [
            ("hardware.profile-draft", &["RPT-107"][..]),
            ("hardware.profile-change", &["RPT-101", "RPT-102", "RPT-107"]),
            ("hardware.profile-send", &["RPT-101", "RPT-102", "RPT-106", "RPT-107"]),
        ] {
            assert_eq!(action(id).errors(), errors, "{id}");
        }
    }

    #[test]
    fn the_text_of_a_sent_profile_is_answered_byte_for_byte() {
        let prepared =
            action("hardware.profile-text").prepare(json!({ "profile": "4f3a9c0e" })).unwrap();
        let text = "{\n  \"format\": \"dukovo-hardware-profile 1\"\n}\n";
        let ran = Ran { status: 0, output: text.into(), errors: String::new() };
        assert_eq!(answer(&prepared, &ran, false).unwrap(), json!({ "text": text }));
    }

    #[test]
    fn the_parts_of_a_machine_are_answered_as_a_secret_and_no_task_keeps_them() {
        for id in ["hardware.profile-draft", "hardware.profile-change", "hardware.profile-text"] {
            assert!(action(id).secret_answer() && !action(id).long(), "{id}");
            assert!(!action(id).changes(), "{id}");
        }
        for id in ["hardware.profile-send", "hardware.profile-delete"] {
            assert!(action(id).private() && !action(id).long(), "{id}");
        }
    }

    #[test]
    fn an_ai_client_lists_the_profiles_and_never_sends_or_deletes_one() {
        assert!(offer(action("hardware.profiles")).is_ok());
        for id in ["hardware.profile-send", "hardware.profile-delete"] {
            assert_eq!(offer(action(id)), Err(Never::OwnChange), "{id}");
        }
        for id in ["hardware.profile-draft", "hardware.profile-change", "hardware.profile-text"] {
            assert_eq!(offer(action(id)), Err(Never::Secret), "{id}");
        }
    }

    #[test]
    fn a_person_of_any_kind_asks_and_reportd_is_what_refuses_who_is_no_administrator() {
        let reader = Caller::Session { name: "alice", admin: false, unlocked: false };
        let locked = Caller::Session { name: "chase", admin: true, unlocked: false };
        for id in [
            "hardware.profiles",
            "hardware.profile-draft",
            "hardware.profile-change",
            "hardware.profile-send",
            "hardware.profile-text",
            "hardware.profile-delete",
        ] {
            assert!(authorize(&reader, action(id)).is_ok(), "{id}");
            assert!(authorize(&locked, action(id)).is_ok(), "{id}");
        }
        let token = Scopes::parse("hardware:read").unwrap();
        let token = Caller::Token { name: "chase", scopes: &token };
        assert!(authorize(&token, action("hardware.profiles")).is_ok());
        assert!(authorize(&token, action("hardware.profile-send")).is_err());
    }
}
