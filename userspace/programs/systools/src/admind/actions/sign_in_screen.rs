// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the Accounts page does for the graphical sign-in (Phase 22a, ADRs
//! 1120 to 1127), as the commands do at the machine: the guest turned on
//! and off (`session guest`), the sessions at the screens listed and ended
//! (`session list`, `session end`), and the sign-in screen's settings
//! read and set (`session settings`, which writes
//! `/system/settings/session.toml`). Each runs as an administrator: the
//! commands are root's. The area is `accounts`, the scope a token needs.
//!
//! An account's picture is not here: a picture is more than an action's
//! input holds, so `routes::picture` takes it and runs `user picture`.
//!
//! The addresses begin `/api/1/screen/`, which no account's name can take
//! the place of.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::accounts::check_name;
use super::{Action, Args, Bad, Examples, Field, Nothing, Runs, Tests, Undo};
use crate::session_settings;

/// The area of these actions: the scope a token needs, `accounts`.
const AREA: &str = "accounts";

/// The tests of these actions, which `lab/actions.toml` names.
const TESTS: Tests = Tests {
    checks: "admind::actions::sign_in_screen::tests",
    route: "admin-accounts",
    same_as_command: "admin-accounts",
    browser: "web-console/accounts",
    ansible: "web-console/ansible",
};

/// The file `session settings` writes.
pub const SETTINGS: &str = "/system/settings/session.toml";

/// The guest, turned on or off.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Guest {
    pub on: bool,
    /// Whether a guest session that runs is ended first, when turning off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<bool>,
}

impl Args for Guest {
    const FIELDS: &'static [Field] = &[
        Field::flag("on", "Whether people may use this computer as the guest."),
        Field::flag(
            "now",
            "When turning the guest off: end the guest session that runs first. What the guest \
             did not save is lost.",
        )
        .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        if self.on && self.now == Some(true) {
            return Err(Bad {
                field: "now",
                why: "A guest session is ended only when the guest is turned off. Nothing was \
                      changed."
                    .into(),
            });
        }
        Ok(())
    }
}

/// `session guest on` or `session guest off [--now]`: turns the guest on
/// or off. authd keeps the guest's account.
pub struct GuestSet;

impl Action for GuestSet {
    const ID: &'static str = "accounts.guest-set";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/screen/guest/set";
    const RUNS: Runs = Runs::AsAdministrator;
    const ERRORS: &'static [&'static str] = &["SES-103", "SES-105"];
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Turn the guest on or off";
    type Args = Guest;

    fn argv(args: &Guest) -> Vec<String> {
        let mut argv: Vec<String> = ["session", "guest"].map(String::from).to_vec();
        argv.push(if args.on { "on" } else { "off" }.into());
        if args.now == Some(true) {
            argv.push("--now".into());
        }
        argv
    }

    fn examples() -> Examples<Guest> {
        Examples {
            good: vec![Guest { on: true, now: None }],
            bad: vec![
                json!({ "on": true, "now": true }),
                json!({ "on": "yes" }),
                json!({ "now": true }),
            ],
            undo: Some(Undo { action: Self::ID, args: json!({ "on": false, "now": true }) }),
        }
    }
}

/// `session list --json`: the sessions at the screens, each `{session,
/// name, state, since}`.
pub struct Screens;

impl Action for Screens {
    const ID: &'static str = "accounts.screens";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/screen/sessions";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "List the sessions at the screens";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["session", "list", "--json"].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// A session at a screen to end.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenSession {
    pub session: String,
}

impl Args for ScreenSession {
    const FIELDS: &'static [Field] = &[Field::text(
        "session",
        "The session's number, as session list gives it.",
        1,
        18,
        Some("^(0|[1-9][0-9]{0,17})$"),
    )];

    fn check(&self) -> Result<(), Bad> {
        let plain = self.session.parse::<u64>().is_ok_and(|n| n.to_string() == self.session);
        if plain {
            return Ok(());
        }
        Err(Bad {
            field: "session",
            why: "A session at a screen is a number, as session list gives it. Nothing was ended."
                .into(),
        })
    }
}

/// `session end N`: ends a session at a screen and what it runs.
pub struct ScreenEnd;

impl Action for ScreenEnd {
    const ID: &'static str = "accounts.screen-end";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/screen/sessions/{session}/end";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "End a session at a screen";
    type Args = ScreenSession;

    fn argv(args: &ScreenSession) -> Vec<String> {
        ["session", "end", args.session.as_str()].map(String::from).to_vec()
    }

    fn subject(args: &ScreenSession) -> Option<String> {
        Some(args.session.clone())
    }

    fn examples() -> Examples<ScreenSession> {
        Examples {
            good: vec![ScreenSession { session: "4095".into() }],
            bad: vec![
                json!({ "session": "x" }),
                json!({ "session": "007" }),
                json!({ "session": "-1" }),
                json!({}),
            ],
            undo: None,
        }
    }
}

/// `session settings --json`: what session.toml says for the sign-in
/// screen.
pub struct SignInScreen;

impl Action for SignInScreen {
    const ID: &'static str = "accounts.sign-in-screen";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/screen/settings";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show the sign-in screen's settings";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["session", "settings", "--json"].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// The most seconds `lock-after-most` takes: a day.
const LOCK_AFTER_MOST_MAX: i64 = 86_400;

/// Who may shut down or restart from the sign-in screen.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Power {
    Anyone,
    Administrators,
}

impl Power {
    /// The word `session settings` takes.
    fn word(self) -> &'static str {
        match self {
            Power::Anyone => "anyone",
            Power::Administrators => "administrators",
        }
    }
}

/// The sign-in screen's settings to change; each is left as it is when
/// left out.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_people: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_at_sign_in: Option<Power>,
    /// `off`, or the name of the account that signs in at start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_sign_in: Option<String>,
    /// Seconds; 0 is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_after_most: Option<i64>,
}

impl Args for ScreenSettings {
    const FIELDS: &'static [Field] = &[
        Field::flag("show_people", "Whether the sign-in screen shows a tile for each person.")
            .optional(),
        Field::one_of(
            "power_at_sign_in",
            "Who may shut down or restart from the sign-in screen: anyone or administrators.",
            &["anyone", "administrators"],
        )
        .optional(),
        Field::text(
            "auto_sign_in",
            "The account that signs in at start with no password, or off.",
            1,
            accounts::NAME_MAX,
            Some("^(off|(?!help$)[a-z_][a-z0-9_.-]*)$"),
        )
        .optional(),
        Field::number(
            "lock_after_most",
            "The longest a session may stay without input before it locks, in seconds; 0 leaves \
             it to each person.",
            0,
            LOCK_AFTER_MOST_MAX,
        )
        .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        if let Some(name) = self.auto_sign_in.as_deref().filter(|name| *name != "off") {
            check_name(name).map_err(|bad| Bad { field: "auto_sign_in", ..bad })?;
        }
        if self.lock_after_most.is_some_and(|seconds| !(0..=LOCK_AFTER_MOST_MAX).contains(&seconds))
        {
            return Err(Bad {
                field: "lock_after_most",
                why: format!(
                    "The time is 0, which leaves it to each person, or 1 to {LOCK_AFTER_MOST_MAX} \
                     seconds. Nothing was changed."
                ),
            });
        }
        let none = self.show_people.is_none()
            && self.power_at_sign_in.is_none()
            && self.auto_sign_in.is_none()
            && self.lock_after_most.is_none();
        if none {
            return Err(Bad {
                field: "show_people",
                why: "Give at least one setting to change. Nothing was changed.".into(),
            });
        }
        Ok(())
    }
}

/// `session settings [--show-people on|off] ...`: sets what the sign-in
/// screen shows and who may shut down from it. A change takes effect when
/// sessiond starts again, which locks every session, so the command does
/// not restart it.
pub struct SignInScreenSet;

impl Action for SignInScreenSet {
    const ID: &'static str = "accounts.sign-in-screen-set";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/screen/settings/set";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Change the sign-in screen's settings";
    type Args = ScreenSettings;

    fn argv(args: &ScreenSettings) -> Vec<String> {
        let mut argv: Vec<String> = ["session", "settings"].map(String::from).to_vec();
        if let Some(show) = args.show_people {
            argv.extend(["--show-people".into(), if show { "on" } else { "off" }.into()]);
        }
        if let Some(power) = &args.power_at_sign_in {
            argv.extend(["--power-at-sign-in".into(), power.word().into()]);
        }
        if let Some(name) = &args.auto_sign_in {
            argv.extend(["--auto-sign-in".into(), name.clone()]);
        }
        if let Some(seconds) = args.lock_after_most {
            let word = if seconds == 0 { "off".to_string() } else { seconds.to_string() };
            argv.extend(["--lock-after-most".into(), word]);
        }
        argv
    }

    fn files(_: &ScreenSettings) -> Vec<String> {
        vec![SETTINGS.into()]
    }

    /// `session settings` writes nothing when the file says it already.
    fn keeps_file(args: &ScreenSettings, _: &str, text: Option<&str>) -> Option<bool> {
        session_settings::keeps(&Self::argv(args)[2..], text.unwrap_or_default())
    }

    fn examples() -> Examples<ScreenSettings> {
        Examples {
            good: vec![ScreenSettings {
                show_people: Some(false),
                power_at_sign_in: None,
                auto_sign_in: None,
                lock_after_most: None,
            }],
            bad: vec![
                json!({}),
                json!({ "power_at_sign_in": "nobody" }),
                json!({ "auto_sign_in": "A b" }),
                json!({ "auto_sign_in": "help" }),
                json!({ "lock_after_most": 86_401 }),
                json!({ "lock_after_most": -1 }),
                json!({ "show_people": "yes" }),
            ],
            undo: Some(Undo { action: Self::ID, args: json!({ "show_people": true }) }),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::super::{REGISTRY, Registered};
    use crate::admind::errors::Kind;

    fn action(id: &str) -> &'static dyn Registered {
        *REGISTRY.iter().find(|action| action.id() == id).unwrap()
    }

    fn argv(id: &str, args: Value) -> Vec<String> {
        action(id).prepare(args).unwrap().argv
    }

    fn refused(id: &str, args: Value) -> (Kind, Option<&'static str>, String) {
        let failure = action(id).prepare(args).unwrap_err();
        (failure.kind, failure.field, failure.detail)
    }

    #[test]
    fn the_guest_is_turned_on_and_off_and_off_may_end_what_runs() {
        let guest = action("accounts.guest-set");
        assert_eq!(
            (guest.changes(), guest.runs(), guest.path(), guest.errors()),
            (
                true,
                super::Runs::AsAdministrator,
                "/api/1/screen/guest/set",
                ["SES-103", "SES-105"].as_slice()
            )
        );
        assert_eq!(argv("accounts.guest-set", json!({ "on": true })), ["session", "guest", "on"]);
        assert_eq!(
            argv("accounts.guest-set", json!({ "on": true, "now": false })),
            ["session", "guest", "on"]
        );
        assert_eq!(argv("accounts.guest-set", json!({ "on": false })), ["session", "guest", "off"]);
        assert_eq!(
            argv("accounts.guest-set", json!({ "on": false, "now": true })),
            ["session", "guest", "off", "--now"]
        );
        assert!(guest.prepare(json!({ "on": false })).unwrap().ansible.become_root);
    }

    #[test]
    fn the_guest_is_not_ended_by_turning_it_on_and_takes_nothing_else() {
        let (kind, field, why) = refused("accounts.guest-set", json!({ "on": true, "now": true }));
        assert_eq!((kind, field), (Kind::BadValue, Some("now")));
        assert_eq!(
            why,
            "A guest session is ended only when the guest is turned off. Nothing was changed."
        );
        for bad in [json!({}), json!({ "on": "yes" }), json!({ "on": true, "all": true })] {
            assert_eq!(refused("accounts.guest-set", bad).0, Kind::BadRequest);
        }
    }

    #[test]
    fn the_sessions_at_the_screens_are_an_administrator_s_read() {
        let list = action("accounts.screens");
        assert_eq!(
            (list.changes(), list.runs(), list.path(), list.posts()),
            (false, super::Runs::AsAdministrator, "/api/1/screen/sessions", false)
        );
        assert_eq!(argv("accounts.screens", json!({})), ["session", "list", "--json"]);
        assert_eq!(refused("accounts.screens", json!({ "all": true })).0, Kind::BadRequest);
    }

    #[test]
    fn a_session_at_a_screen_is_a_plain_number() {
        let words = "A session at a screen is a number, as session list gives it. Nothing was \
                     ended.";
        for bad in ["", "x", "007", "+3", "-1", "1 2", "1\n", "18446744073709551616", "1.5"] {
            let (kind, field, why) = refused("accounts.screen-end", json!({ "session": bad }));
            assert_eq!((kind, field), (Kind::BadValue, Some("session")), "{bad:?}");
            assert!(why == words || kind == Kind::BadValue, "{bad:?}: {why}");
        }
        let (_, _, why) =
            refused("accounts.screen-end", json!({ "session": "18446744073709551616" }));
        assert_eq!(why, words);
        for good in ["0", "7", "4095", "123456789012345678"] {
            assert_eq!(
                argv("accounts.screen-end", json!({ "session": good })),
                ["session", "end", good]
            );
        }
        assert_eq!(refused("accounts.screen-end", json!({})).0, Kind::BadRequest);
        assert_eq!(action("accounts.screen-end").path(), "/api/1/screen/sessions/{session}/end");
    }

    #[test]
    fn the_settings_are_read_by_the_command_and_changed_with_the_given_ones_only() {
        assert_eq!(argv("accounts.sign-in-screen", json!({})), ["session", "settings", "--json"]);
        let set = |args: Value| argv("accounts.sign-in-screen-set", args);
        assert_eq!(
            set(json!({ "show_people": false })),
            ["session", "settings", "--show-people", "off"]
        );
        assert_eq!(
            set(json!({
                "show_people": true, "power_at_sign_in": "administrators",
                "auto_sign_in": "ann", "lock_after_most": 600
            })),
            [
                "session",
                "settings",
                "--show-people",
                "on",
                "--power-at-sign-in",
                "administrators",
                "--auto-sign-in",
                "ann",
                "--lock-after-most",
                "600"
            ]
        );
        assert_eq!(
            set(json!({ "auto_sign_in": "off", "lock_after_most": 0 })),
            ["session", "settings", "--auto-sign-in", "off", "--lock-after-most", "off"]
        );
        let prepared = action("accounts.sign-in-screen-set")
            .prepare(json!({ "power_at_sign_in": "anyone" }))
            .unwrap();
        assert_eq!(prepared.files, [super::SETTINGS]);
        assert!(action("accounts.sign-in-screen-set").compares());
    }

    #[test]
    fn a_setting_that_is_none_or_out_of_range_is_refused() {
        let set = |args: Value| refused("accounts.sign-in-screen-set", args);
        let (kind, field, _) = set(json!({}));
        assert_eq!((kind, field), (Kind::BadValue, Some("show_people")));
        for bad in ["A b", "help", "Ann", "../x", ""] {
            let (kind, field, _) = set(json!({ "auto_sign_in": bad }));
            assert_eq!(
                field.filter(|_| kind == Kind::BadValue).or(Some("")),
                Some("auto_sign_in"),
                "{bad:?}"
            );
        }
        for bad in [json!({ "power_at_sign_in": "nobody" }), json!({ "show_people": "yes" })] {
            assert_eq!(set(bad).0, Kind::BadRequest);
        }
        for bad in [86_401, -1] {
            let (kind, field, _) = set(json!({ "lock_after_most": bad }));
            assert_eq!((kind, field), (Kind::BadValue, Some("lock_after_most")), "{bad}");
        }
        for good in ["ann", "off", "_x", "a.b"] {
            assert!(
                action("accounts.sign-in-screen-set")
                    .prepare(json!({ "auto_sign_in": good }))
                    .is_ok(),
                "{good}"
            );
        }
        assert!(
            action("accounts.sign-in-screen-set")
                .prepare(json!({ "lock_after_most": 86_400 }))
                .is_ok()
        );
    }

    #[test]
    fn check_mode_knows_what_the_file_says_already() {
        let keeps = |args: Value, text| {
            action("accounts.sign-in-screen-set").keeps_file(&args, super::SETTINGS, text)
        };
        let file = "# ours\nshow-people = false\nlock-after-most = 600\n";
        assert_eq!(keeps(json!({ "show_people": false }), Some(file)), Some(true));
        assert_eq!(keeps(json!({ "show_people": true }), Some(file)), Some(false));
        let both = json!({ "show_people": false, "lock_after_most": 0 });
        assert_eq!(keeps(both, Some(file)), Some(false));
        // Off takes a key away, so where there is none it changes nothing.
        assert_eq!(keeps(json!({ "auto_sign_in": "off" }), Some(file)), Some(true));
        assert_eq!(keeps(json!({ "auto_sign_in": "off" }), None), Some(true));
        assert_eq!(keeps(json!({ "show_people": true }), None), Some(false));
        // The command fails on such a file.
        assert_eq!(keeps(json!({ "show_people": true }), Some("show-people = \n")), None);
    }
}
