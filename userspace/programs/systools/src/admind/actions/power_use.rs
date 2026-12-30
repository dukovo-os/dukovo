// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the machine's power is used for, and how it saves some, from the
//! console's Hardware page (ADRs 1185 and 1186): what it draws and which
//! programs keep its processors from resting (`power usage`), and the
//! performance profile (`tune`, `tune set`).
//!
//! `power usage` counts for ten seconds before it answers. It runs as root,
//! who alone may read the processors' energy counters: how fast they move
//! tells of what other people's programs compute.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::power::AREA;
use super::{Action, Args, Bad, Examples, Field, Nothing, Runs, Tests, Undo};
use crate::tune;

/// The file that keeps the profile chosen (tune(8)).
const CHOSEN: &str = "/system/settings/tune.toml";

/// The longest name of a profile the console takes.
const NAME_MOST: usize = 40;

/// The tests of these actions, which `lab/actions.toml` names.
const TESTS: Tests = Tests {
    checks: "admind::actions::power_use::tests",
    route: "admin-hardware",
    same_as_command: "admin-hardware",
    browser: "web-console/hardware",
    ansible: "web-console/ansible",
};

/// `power usage --json`: what the machine draws, and which programs use it.
pub struct Usage;

impl Action for Usage {
    const ID: &'static str = "power.usage";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/power/usage";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show what uses this machine's power";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["power", "usage", "--json"].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// `tune --json`: the performance profile in use, and those there are.
pub struct Profile;

impl Action for Profile {
    const ID: &'static str = "power.profile";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/power/profile";
    const RUNS: Runs = Runs::AsThePerson;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show the performance profile";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["tune", "--json"].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// What to change; each is left as it is when left out.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    /// The profile's name, as `tune list` has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The charge, in percent, at which a low battery saves power.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saver_below: Option<i64>,
}

impl Args for Wanted {
    const FIELDS: &'static [Field] = &[
        Field::text(
            "profile",
            "The profile's name, as `tune list` has it.",
            1,
            NAME_MOST,
            Some("^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"),
        )
        .optional(),
        Field::number(
            "saver_below",
            "At how many percent of charge a machine on its battery saves power whatever the \
             profile is; 0 for never.",
            0,
            100,
        )
        .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        let bad = |field, why: &str| Err(Bad { field, why: format!("{why} Nothing was changed.") });
        if self.profile.is_none() && self.saver_below.is_none() {
            return bad("profile", "Give a profile, or the charge at which to save power.");
        }
        let plain = |name: &String| {
            let ends = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
            name.len() <= NAME_MOST
                && ends(name.chars().next())
                && ends(name.chars().last())
                && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        if !self.profile.as_ref().is_none_or(plain) {
            return bad(
                "profile",
                "A profile's name is lowercase letters, digits and dashes between them.",
            );
        }
        if self.saver_below.is_some_and(|percent| !(0..=100).contains(&percent)) {
            return bad("saver_below", "The charge is a number from 0 to 100.");
        }
        Ok(())
    }
}

/// `tune set [NAME] [--saver-below PERCENT]`: chooses the profile, which the
/// kernel has when this is answered.
pub struct ProfileSet;

impl Action for ProfileSet {
    const ID: &'static str = "power.profile-set";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/power/profile/set";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Change the performance profile";
    type Args = Wanted;

    fn argv(args: &Wanted) -> Vec<String> {
        let mut argv = ["tune", "set"].map(String::from).to_vec();
        argv.extend(args.profile.clone());
        if let Some(percent) = args.saver_below {
            argv.extend(["--saver-below".into(), percent.to_string()]);
        }
        argv
    }

    fn files(_: &Wanted) -> Vec<String> {
        vec![CHOSEN.into()]
    }

    /// `tune set` leaves a file that has the choice already as it is, and
    /// makes one where there is none.
    fn keeps_file(args: &Wanted, _: &str, text: Option<&str>) -> Option<bool> {
        let saver = args.saver_below.map(u8::try_from).transpose().ok()?;
        Some(tune::keeps(args.profile.as_deref(), saver, text.unwrap_or_default()))
    }

    fn subject(args: &Wanted) -> Option<String> {
        args.profile.clone()
    }

    fn examples() -> Examples<Wanted> {
        Examples {
            good: vec![
                Wanted { profile: Some("throughput".into()), ..Wanted::default() },
                Wanted { profile: Some("balanced".into()), saver_below: Some(20) },
            ],
            bad: vec![
                json!({}),
                json!({ "profile": "../balanced" }),
                json!({ "profile": "--help" }),
                json!({ "profile": "" }),
                json!({ "saver_below": 101 }),
                json!({ "saver_below": -1 }),
                json!({ "saver_below": "low" }),
                json!({ "name": "balanced" }),
            ],
            undo: Some(Undo { action: Self::ID, args: json!({ "profile": "balanced" }) }),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::super::{REGISTRY, Registered};
    use super::*;

    /// The registered action `id`.
    fn action(id: &str) -> &'static dyn Registered {
        *REGISTRY.iter().find(|action| action.id() == id).unwrap()
    }

    #[test]
    fn a_profile_and_the_charge_become_one_command() {
        let argv = |args: Value| action("power.profile-set").prepare(args).unwrap().argv;
        assert_eq!(argv(json!({ "profile": "power-saver" })), ["tune", "set", "power-saver"]);
        assert_eq!(argv(json!({ "saver_below": 0 })), ["tune", "set", "--saver-below", "0"]);
        let both = action("power.profile-set")
            .prepare(json!({ "profile": "balanced", "saver_below": 15 }))
            .unwrap();
        assert_eq!(both.argv, ["tune", "set", "balanced", "--saver-below", "15"]);
        assert_eq!(both.files, [CHOSEN]);
        assert_eq!(both.ansible.name, "Change the performance profile: balanced");
        for (wrong, field) in [
            (json!({}), "profile"),
            (json!({ "profile": "Balanced" }), "profile"),
            (json!({ "profile": "-q" }), "profile"),
            (json!({ "profile": "a-" }), "profile"),
            (json!({ "saver_below": 101 }), "saver_below"),
        ] {
            let failure = action("power.profile-set").prepare(wrong).unwrap_err();
            assert_eq!(failure.field, Some(field));
        }
    }

    #[test]
    fn each_is_where_and_whom_the_design_says() {
        let argv = |id| action(id).prepare(json!({})).unwrap().argv;
        assert_eq!(argv("power.usage"), ["power", "usage", "--json"]);
        assert_eq!(argv("power.profile"), ["tune", "--json"]);
        for (id, path, changes, runs) in [
            ("power.usage", "/api/1/power/usage", false, Runs::AsAdministrator),
            ("power.profile", "/api/1/power/profile", false, Runs::AsThePerson),
            ("power.profile-set", "/api/1/power/profile/set", true, Runs::AsAdministrator),
        ] {
            let action = action(id);
            assert_eq!((action.path(), action.changes(), action.runs()), (path, changes, runs));
            assert_eq!((action.area(), action.long(), action.restarts()), ("power", false, None));
        }
        assert!(action("power.profile-set").compares());
    }

    #[test]
    fn check_mode_knows_what_the_file_says_already() {
        let keeps = |args: Value, text| action("power.profile-set").keeps_file(&args, CHOSEN, text);
        let file = "# What tune(8) applies at each start; `elevate tune set` writes it.\n\
                    profile = \"balanced\"\nsaver-below = 20\n";
        assert_eq!(keeps(json!({ "profile": "balanced" }), Some(file)), Some(true));
        assert_eq!(keeps(json!({ "saver_below": 20 }), Some(file)), Some(true));
        let other = json!({ "profile": "balanced", "saver_below": 0 });
        assert_eq!(keeps(other, Some(file)), Some(false));
        assert_eq!(keeps(json!({ "profile": "balanced" }), None), Some(false));
        // One that does not read is written afresh.
        assert_eq!(keeps(json!({ "profile": "balanced" }), Some("profile = 3\n")), Some(false));
    }
}
