// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's sleep from the console (ADRs 1182 and 1183), on the
//! Hardware page: what keeps it awake and how it last slept (`power
//! status`), putting it to sleep (`power sleep`), and when it sleeps by
//! itself, with what the lid, the power button and an almost empty battery
//! do (`session settings`, which writes `/system/settings/session.toml`).
//!
//! `power.sleep` is answered once the machine is awake again: admind stands
//! still with every other program meanwhile, its clock too, so that no time
//! limit runs out. A browser whose connection ends meanwhile sends the
//! request again by itself, which `--once` keeps from being a second sleep. Nothing wakes the machine over the network, which the
//! page says before it asks.
//!
//! Reading the settings is an administrator's, as the command is root's;
//! the sleep's status is anyone's, as Spark's power socket tells it.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::power::AREA;
use super::sign_in_screen::SETTINGS;
use super::{Action, Args, Bad, Examples, Field, Nothing, Runs, Tests, Type, Undo};
use crate::session_settings;

/// The tests of these actions, which `lab/actions.toml` names. The boot
/// test sleeps for a minute; a lab machine is put to sleep by the lab's own
/// power tests alone.
const TESTS: Tests = Tests {
    checks: "admind::actions::sleep::tests",
    route: "admin-hardware",
    same_as_command: "admin-hardware",
    browser: "web-console/hardware",
    ansible: "web-console/ansible",
};

/// `power status --json`: who keeps the machine awake, and its last sleep.
pub struct Status;

impl Action for Status {
    const ID: &'static str = "power.sleep-status";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/power/sleep";
    const RUNS: Runs = Runs::AsThePerson;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show what keeps this machine awake, and its last sleep";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["power", "status", "--json"].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// The most minutes a sleep may be asked for: thirty days.
const MINUTES_MOST: i64 = 30 * 24 * 60;

/// How long to sleep.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Asleep {
    /// After how many minutes the machine wakes by itself; without, it
    /// sleeps until somebody at it wakes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<i64>,
}

impl Args for Asleep {
    const FIELDS: &'static [Field] = &[Field::number(
        "minutes",
        "How long to sleep, in minutes, or leave it out to sleep until somebody at the machine \
         wakes it.",
        1,
        MINUTES_MOST,
    )
    .optional()];

    fn check(&self) -> Result<(), Bad> {
        match self.minutes {
            Some(minutes) if !(1..=MINUTES_MOST).contains(&minutes) => Err(Bad {
                field: "minutes",
                why: format!(
                    "A sleep is 1 to {MINUTES_MOST} minutes long, or until somebody at the \
                     machine wakes it. The machine did not sleep."
                ),
            }),
            _ => Ok(()),
        }
    }
}

/// `power sleep --once [--for MINUTESm]`: puts the machine to sleep now.
/// Whoever uses it at its screens finds their session locked.
pub struct Sleep;

impl Action for Sleep {
    const ID: &'static str = "power.sleep";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/power/sleep/now";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Put this machine to sleep";
    type Args = Asleep;

    fn argv(args: &Asleep) -> Vec<String> {
        let mut argv = ["power", "sleep", "--once"].map(String::from).to_vec();
        if let Some(minutes) = args.minutes {
            argv.extend(["--for".into(), format!("{minutes}m")]);
        }
        argv
    }

    fn subject(args: &Asleep) -> Option<String> {
        args.minutes.map(|minutes| format!("for {minutes} min"))
    }

    fn examples() -> Examples<Asleep> {
        Examples {
            good: vec![Asleep { minutes: Some(1) }, Asleep { minutes: None }],
            bad: vec![
                json!({ "minutes": 0 }),
                json!({ "minutes": MINUTES_MOST + 1 }),
                json!({ "minutes": "8h" }),
                json!({ "seconds": 60 }),
            ],
            // A machine that slept is awake again when this is answered.
            undo: None,
        }
    }
}

/// `session settings --json`: when the machine sleeps by itself, beside the
/// sign-in screen's settings, which are in the same file.
pub struct Settings;

impl Action for Settings {
    const ID: &'static str = "power.sleep-settings";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/power/sleep/settings";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show when this machine sleeps";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["session", "settings", "--json"].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// The settings to change; each is left as it is when left out. Each is
/// `session settings`' option of the same name, with `-` for `_`.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep_on_battery: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lid_close: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lid_close_on_battery: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_button: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery_critical: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery_critical_does: Option<String>,
}

/// The longest idle time, in seconds: a day, as `session settings` takes it.
const IDLE_MOST: i64 = 86_400;

/// What closing the lid may do.
const LID: &[&str] = &["sleep", "lock", "nothing"];

impl Args for Wanted {
    const FIELDS: &'static [Field] = &[
        Field::number(
            "sleep",
            "After how many seconds without input the machine sleeps while it is plugged in; 0 \
             for never.",
            0,
            IDLE_MOST,
        )
        .optional(),
        Field::number(
            "sleep_on_battery",
            "After how many seconds without input the machine sleeps while it runs on its \
             battery; 0 for never.",
            0,
            IDLE_MOST,
        )
        .optional(),
        Field::one_of("lid_close", "What closing the lid does while it is plugged in.", LID)
            .optional(),
        Field::one_of("lid_close_on_battery", "What closing the lid does on the battery.", LID)
            .optional(),
        Field::one_of(
            "power_button",
            "What a press of the power button does.",
            &["shut-down", "sleep", "nothing"],
        )
        .optional(),
        Field::number(
            "battery_critical",
            "At how many percent the battery is almost empty, and the machine shuts down or \
             sleeps; 0 for never.",
            0,
            20,
        )
        .optional(),
        Field::one_of(
            "battery_critical_does",
            "What the machine does when its battery is almost empty.",
            &["shut-down", "sleep"],
        )
        .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        let given = self.given();
        if given.is_empty() {
            return Err(Bad {
                field: "sleep",
                why: "Give at least one setting to change. Nothing was changed.".into(),
            });
        }
        for (field, value) in given {
            let why = match (field.kind, value) {
                (Type::Number { min, max }, Value::Number(number))
                    if !number.as_i64().is_some_and(|number| (min..=max).contains(&number)) =>
                {
                    format!("It is a number from {min} to {max}.")
                }
                (Type::OneOf(words), Value::String(word)) if !words.contains(&word.as_str()) => {
                    format!("It is {}.", words.join(" or "))
                }
                _ => continue,
            };
            return Err(Bad { field: field.name, why: format!("{why} Nothing was changed.") });
        }
        Ok(())
    }
}

impl Wanted {
    /// The settings that are given, in the order of [`Args::FIELDS`].
    fn given(&self) -> Vec<(&'static Field, Value)> {
        let values = serde_json::to_value(self).unwrap_or_default();
        let given =
            |field: &'static Field| values.get(field.name).map(|value| (field, value.clone()));
        Self::FIELDS.iter().filter_map(given).collect()
    }
}

/// `session settings [--sleep SECONDS] ...`: sets when the machine sleeps
/// by itself. It counts at once: the command tells sessiond(8).
pub struct SettingsSet;

impl Action for SettingsSet {
    const ID: &'static str = "power.sleep-settings-set";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/power/sleep/settings/set";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Change when this machine sleeps";
    type Args = Wanted;

    fn argv(args: &Wanted) -> Vec<String> {
        let mut argv = ["session", "settings"].map(String::from).to_vec();
        for (field, value) in args.given() {
            argv.push(format!("--{}", field.name.replace('_', "-")));
            argv.push(match value {
                Value::Number(number) if number.as_i64() == Some(0) => "off".into(),
                Value::String(word) => word,
                other => other.to_string(),
            });
        }
        argv
    }

    fn files(_: &Wanted) -> Vec<String> {
        vec![SETTINGS.into()]
    }

    /// `session settings` writes nothing when the file says it already.
    fn keeps_file(args: &Wanted, _: &str, text: Option<&str>) -> Option<bool> {
        session_settings::keeps(&Self::argv(args)[2..], text.unwrap_or_default())
    }

    fn examples() -> Examples<Wanted> {
        Examples {
            good: vec![
                Wanted { sleep: Some(3600), ..Wanted::default() },
                Wanted {
                    lid_close: Some("lock".into()),
                    battery_critical_does: Some("sleep".into()),
                    ..Wanted::default()
                },
            ],
            bad: vec![
                json!({}),
                json!({ "sleep": -1 }),
                json!({ "sleep_on_battery": IDLE_MOST + 1 }),
                json!({ "lid_close": "shut-down" }),
                json!({ "power_button": "restart" }),
                json!({ "battery_critical": 21 }),
                json!({ "battery_critical_does": "nothing" }),
                json!({ "show_people": true }),
            ],
            undo: Some(Undo { action: Self::ID, args: json!({ "sleep": 0 }) }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{REGISTRY, Registered};
    use super::*;

    /// The registered action `id`.
    fn action(id: &str) -> &'static dyn Registered {
        *REGISTRY.iter().find(|action| action.id() == id).unwrap()
    }

    /// The command `id` makes of `args`.
    fn argv(id: &str, args: Value) -> Vec<String> {
        action(id).prepare(args).unwrap().argv
    }

    #[test]
    fn a_sleep_is_until_somebody_wakes_the_machine_or_for_some_minutes() {
        assert_eq!(argv("power.sleep", json!({})), ["power", "sleep", "--once"]);
        assert_eq!(argv("power.sleep", json!({ "minutes": null })), ["power", "sleep", "--once"]);
        let timed = action("power.sleep").prepare(json!({ "minutes": 90 })).unwrap();
        assert_eq!(timed.argv, ["power", "sleep", "--once", "--for", "90m"]);
        assert_eq!(timed.ansible.name, "Put this machine to sleep: for 90 min");
        assert!(timed.ansible.become_root);
        for wrong in [0, -5, MINUTES_MOST + 1] {
            let failure = action("power.sleep").prepare(json!({ "minutes": wrong })).unwrap_err();
            assert_eq!(failure.field, Some("minutes"), "{wrong}");
        }
        assert_eq!(argv("power.sleep-status", json!({})), ["power", "status", "--json"]);
    }

    #[test]
    fn the_settings_become_the_options_of_the_same_names() {
        assert_eq!(argv("power.sleep-settings", json!({})), ["session", "settings", "--json"]);
        let set = action("power.sleep-settings-set");
        let all = json!({
            "battery_critical_does": "sleep", "battery_critical": 0, "power_button": "sleep",
            "lid_close_on_battery": "sleep", "lid_close": "nothing", "sleep_on_battery": 600,
            "sleep": 0,
        });
        let prepared = set.prepare(all).unwrap();
        assert_eq!(
            prepared.argv,
            [
                ["session", "settings"],
                ["--sleep", "off"],
                ["--sleep-on-battery", "600"],
                ["--lid-close", "nothing"],
                ["--lid-close-on-battery", "sleep"],
                ["--power-button", "sleep"],
                ["--battery-critical", "off"],
                ["--battery-critical-does", "sleep"],
            ]
            .concat()
        );
        assert_eq!(prepared.files, [SETTINGS]);
        for (wrong, field) in [
            (json!({ "lid_close": "shut-down" }), "lid_close"),
            (json!({ "sleep": 60, "battery_critical": 21 }), "battery_critical"),
            (json!({}), "sleep"),
        ] {
            assert_eq!(set.prepare(wrong).unwrap_err().field, Some(field));
        }
    }

    #[test]
    fn each_is_where_and_whom_the_design_says() {
        for (id, path, changes, runs) in [
            ("power.sleep-status", "/api/1/power/sleep", false, Runs::AsThePerson),
            ("power.sleep", "/api/1/power/sleep/now", true, Runs::AsAdministrator),
            ("power.sleep-settings", "/api/1/power/sleep/settings", false, Runs::AsAdministrator),
            (
                "power.sleep-settings-set",
                "/api/1/power/sleep/settings/set",
                true,
                Runs::AsAdministrator,
            ),
        ] {
            let action = action(id);
            assert_eq!((action.path(), action.changes(), action.runs()), (path, changes, runs));
            assert_eq!((action.area(), action.long(), action.restarts()), ("power", false, None));
        }
        assert!(action("power.sleep-settings-set").compares());
        assert!(!action("power.sleep").compares());
    }

    #[test]
    fn check_mode_knows_what_the_file_says_already() {
        let keeps = |args: Value, text| {
            action("power.sleep-settings-set").keeps_file(&args, SETTINGS, text)
        };
        let file = "sleep = 3600\nlid-close = \"lock\"\n";
        assert_eq!(keeps(json!({ "sleep": 3600, "lid_close": "lock" }), Some(file)), Some(true));
        assert_eq!(keeps(json!({ "sleep": 3600, "lid_close": "sleep" }), Some(file)), Some(false));
        // Never is written too, as another time may be built in.
        assert_eq!(keeps(json!({ "sleep": 0 }), None), Some(false));
    }
}
