// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the plans that authd holds itself do, and the words that the person
//! is asked with, both made of the plan alone: the one place where a kind of
//! an administrator's work is added.
//!
//! What a plan does is always commands of the system's, each with arguments
//! that are written here. A value from outside takes a place among them only
//! if it is one that is listed here, a number within its bounds, or a name
//! that is no option and no path out of its folder.
//!
//! What a setting is until then stands beside what it becomes, since a person
//! who reads the new value alone may not know that it is another. [`now`]
//! reads it, where it is kept: whoever asks is not taken at their word.

use std::path::Path;

use accounts::request::{PLAN_WORDS_MAX, PlanWords};
use file_versions::Settings as Copies;
use file_work::administrator::{Plan, ServiceAct, Setting, Work};
use file_work::allow::Refused;
use keymap::Keymap;
use settings_file::region;

use super::super::file_service::{FOR_EVERYONE, NAME_MAX, quoted};
use crate::bundled::develop;
use crate::timedatectl::{self, LOCALTIME};
use crate::{reader, service, session_settings};

/// Where the system's commands are.
pub(super) const COMMANDS: &str = "/system/commands";

/// What stands for the value in a [`Key`]'s command.
const VALUE: &str = "{}";

/// What a plan is to a person and to the system.
pub(super) struct Look {
    /// The words of the prompt, which name all that it does.
    pub words: PlanWords,
    /// What does it, one after another: the names of commands of the
    /// system's, each with its arguments.
    pub commands: Vec<Vec<String>>,
}

/// A setting of the whole computer that a plan can name.
struct Key {
    /// Its key.
    key: &'static str,
    /// What it is, on the prompt.
    called: &'static str,
    /// What it takes.
    takes: Takes,
    /// The command that sets it.
    sets: &'static [&'static str],
}

/// What a setting takes.
#[derive(Clone, Copy)]
enum Takes {
    /// One of these, each with what it is on the prompt.
    One(&'static [(&'static str, &'static str)]),
    /// `off`, or whole seconds up to a day.
    Seconds,
    /// A whole number from the first to the second, followed on the prompt
    /// by the third.
    Number(u32, u32, &'static str),
    /// A name of the system's, which the command looks up, such as a time
    /// zone's: shown as it is.
    Name,
    /// A layout of the keyboard, shown by what it is called where the system
    /// has it, and one of an administrator's own by its name.
    Layout,
}

const DAY: u32 = 24 * 60 * 60;
const ON_OFF: Takes = Takes::One(&[("on", "on"), ("off", "off")]);
const LID: Takes = Takes::One(&[("sleep", "sleep"), ("lock", "lock"), ("nothing", "do nothing")]);

/// The settings, in the order of their keys.
const KEYS: [Key; 16] = [
    Key {
        key: "copies.daily",
        called: "Copies of files kept from each day",
        takes: Takes::Number(0, 366, ""),
        sets: &["snap", "set", "--daily", VALUE],
    },
    Key {
        key: "copies.weekly",
        called: "Copies of files kept from each week",
        takes: Takes::Number(0, 366, ""),
        sets: &["snap", "set", "--weekly", VALUE],
    },
    Key {
        key: "developers.allow",
        called: "Everyone may start apps that nobody checked",
        takes: ON_OFF,
        sets: &["bundle", "develop", "--allow", VALUE],
    },
    Key {
        key: "keyboard.layout",
        called: "Keyboard layout",
        takes: Takes::Layout,
        sets: &["keymap", VALUE],
    },
    Key {
        key: "power.battery-critical-does",
        called: "When the battery is almost empty",
        takes: Takes::One(&[("shut-down", "shut down"), ("sleep", "sleep")]),
        sets: &["session", "settings", "--battery-critical-does", VALUE],
    },
    Key {
        key: "power.lid-close",
        called: "When the lid closes",
        takes: LID,
        sets: &["session", "settings", "--lid-close", VALUE],
    },
    Key {
        key: "power.lid-close-on-battery",
        called: "When the lid closes, on battery",
        takes: LID,
        sets: &["session", "settings", "--lid-close-on-battery", VALUE],
    },
    Key {
        key: "power.power-button",
        called: "When the power button is pressed",
        takes: Takes::One(&[
            ("shut-down", "shut down"),
            ("sleep", "sleep"),
            ("nothing", "do nothing"),
        ]),
        sets: &["session", "settings", "--power-button", VALUE],
    },
    Key {
        key: "power.screen-off",
        called: "Turn the screen off",
        takes: Takes::Seconds,
        sets: &["session", "settings", "--screen-off", VALUE],
    },
    Key {
        key: "power.screen-off-on-battery",
        called: "Turn the screen off, on battery",
        takes: Takes::Seconds,
        sets: &["session", "settings", "--screen-off-on-battery", VALUE],
    },
    Key {
        key: "power.sleep",
        called: "Go to sleep",
        takes: Takes::Seconds,
        sets: &["session", "settings", "--sleep", VALUE],
    },
    Key {
        key: "power.sleep-on-battery",
        called: "Go to sleep, on battery",
        takes: Takes::Seconds,
        sets: &["session", "settings", "--sleep-on-battery", VALUE],
    },
    Key {
        key: "reader.rate",
        called: "The screen reader reads",
        takes: Takes::Number(80, 450, " words a minute"),
        sets: &["reader", "rate", VALUE],
    },
    Key {
        key: "reader.voice",
        called: "The screen reader's voice",
        takes: Takes::Name,
        sets: &["reader", "voice", VALUE],
    },
    Key {
        key: "time.automatic",
        called: "Set the clock from the internet",
        takes: Takes::One(&[("true", "on"), ("false", "off")]),
        sets: &["timedatectl", "set-ntp", VALUE],
    },
    Key {
        key: "time.zone",
        called: "Time zone",
        takes: Takes::Name,
        sets: &["timedatectl", "set-timezone", VALUE],
    },
];

impl Takes {
    /// `value` as the prompt says it; none for one that is not taken.
    fn shown(self, value: &str) -> Option<String> {
        // Written in one way only, so that nothing reads it otherwise.
        let number = value.parse::<u32>().ok().filter(|number| number.to_string() == value);
        match self {
            Takes::One(values) => {
                values.iter().find(|(word, _)| *word == value).map(|(_, said)| (*said).to_owned())
            }
            Takes::Seconds if value == "off" => Some("never".to_owned()),
            Takes::Seconds => number.filter(|seconds| (1..=DAY).contains(seconds)).map(after),
            Takes::Number(least, most, unit) => number
                .filter(|number| (least..=most).contains(number))
                .map(|number| format!("{number}{unit}")),
            Takes::Name => Some(value.to_owned()),
            Takes::Layout => {
                let built = Keymap::builtin(value).map(|layout| layout.name);
                Some(built.unwrap_or_else(|| value.to_owned()))
            }
        }
    }
}

/// `seconds` from the last touch on.
fn after(seconds: u32) -> String {
    let (count, unit) = match seconds {
        s if s % 3600 == 0 => (s / 3600, "hour"),
        s if s % 60 == 0 => (s / 60, "minute"),
        s => (s, "second"),
    };
    format!("after {count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// What the setting `key` is now, as a plan writes it; none where that cannot
/// be read, and the prompt then says the new value alone.
pub(super) fn now(key: &str) -> Option<String> {
    let copies = || Copies::read().ok().map(|copies| copies.rule);
    let speech = || {
        let text = settings_file::read(Path::new(reader::PATH)).ok()?;
        Some(reader::Settings::parse(&text.unwrap_or_default()))
    };
    let on = |on| if on { "on" } else { "off" }.to_owned();
    match key {
        "copies.daily" => Some(copies()?.daily.to_string()),
        "copies.weekly" => Some(copies()?.weekly.to_string()),
        "developers.allow" => Some(on(develop::is_allowed())),
        "keyboard.layout" => keymap::chosen().ok(),
        "reader.rate" => Some(speech()?.rate.to_string()),
        "reader.voice" => Some(speech()?.voice),
        "time.automatic" => Some(timedatectl::timed_runs().to_string()),
        "time.zone" => region::zone_of(Path::new(LOCALTIME)),
        _ => session_settings::power(key.strip_prefix("power.")?),
    }
}

/// What `plan`, which the program called `asker` asks for, does. `now` says
/// what each of its settings is until then ([`now`]).
///
/// # Errors
///
/// [`Refused::Unclear`] for a setting that there is none of and a value that
/// it does not take, and what [`Plan::check`] refuses.
pub(super) fn look(
    plan: &Plan,
    asker: &str,
    now: fn(&str) -> Option<String>,
) -> Result<Look, Refused> {
    plan.check()?;
    let places = vec![format!("{} asks for it", quoted(asker))];
    match &plan.work {
        Work::Settings(settings) => {
            let looked: Result<Vec<_>, _> = settings.iter().map(|its| setting(its, now)).collect();
            let (what, commands): (Vec<String>, _) = looked?.into_iter().unzip();
            let heading = match what.len() {
                1 => "Change a setting of this computer?".to_owned(),
                count => format!("Change {count} settings of this computer?"),
            };
            let warnings = vec![FOR_EVERYONE.to_owned()];
            Ok(Look { words: PlanWords { heading, what, places, warnings }, commands })
        }
        // Its question holds the name whole, or is not asked.
        Work::Service { name, .. } if name.len() > NAME_MAX => Err(Refused::TooLong),
        // `service add start` starts no service called add.
        Work::Service { name, .. } if service::is_of_files(name) => {
            Err(Refused::Unclear(format!("no service is started or stopped by the name {name}")))
        }
        Work::Service { name, act } => {
            let (asks, means) = service(*act, &quoted(name));
            let words = PlanWords {
                heading: asks,
                what: vec![means.to_owned()],
                places,
                warnings: vec![FOR_EVERYONE.to_owned()],
            };
            let command = ["service", name, act.word()].map(str::to_owned).to_vec();
            Ok(Look { words, commands: vec![command] })
        }
    }
}

/// What the setting `key` is on the prompt; none for one that there is none
/// of.
pub(super) fn called(key: &str) -> Option<&'static str> {
    KEYS.iter().find(|known| known.key == key).map(|known| known.called)
}

/// The line on the prompt for `setting`, and the command that sets it. `now`
/// says what it is until then.
fn setting(
    Setting { key, value }: &Setting,
    now: fn(&str) -> Option<String>,
) -> Result<(String, Vec<String>), Refused> {
    let known = KEYS.iter().find(|known| known.key == key);
    let known = known.ok_or_else(|| Refused::Unclear(format!("there is no setting {key}")))?;
    let shown = known.takes.shown(value);
    let shown = shown.ok_or_else(|| Refused::Unclear(format!("{key} does not take {value}")))?;
    let word = |word: &&str| if *word == VALUE { value.clone() } else { (*word).to_owned() };
    let was = now(key).and_then(|was| known.takes.shown(&was)).filter(|was| *was != shown);
    let from_to = was.map(|was| format!("{}: {was} to {shown}", known.called));
    // The prompt cuts a longer line, and what it cut would be the new value.
    let line = from_to.filter(|line| line.chars().count() <= PLAN_WORDS_MAX);
    let line = line.unwrap_or_else(|| format!("{}: {shown}", known.called));
    Ok((line, known.sets.iter().map(word).collect()))
}

/// The question about doing `act` with the service `name`, and what it
/// means.
fn service(act: ServiceAct, name: &str) -> (String, &'static str) {
    match act {
        ServiceAct::Start => (format!("Start the service {name}?"), "It runs until it is stopped"),
        ServiceAct::Stop => (
            format!("Stop the service {name}?"),
            "What needs it does not work until it is started again",
        ),
        ServiceAct::Restart => {
            (format!("Restart the service {name}?"), "What needs it does not work for a moment")
        }
        ServiceAct::Enable => (
            format!("Start the service {name} with the computer?"),
            "It starts each time the computer does",
        ),
        ServiceAct::Disable => (
            format!("Stop starting the service {name} with the computer?"),
            "It stays off from the next start on",
        ),
    }
}

#[cfg(test)]
mod tests {
    use accounts::request::PLAN_WHAT_MOST;
    use file_work::administrator::{SETTINGS_MAX, VALUE_MAX};

    use super::*;

    fn sets(key: &str, value: &str) -> Plan {
        let setting = Setting { key: key.into(), value: value.into() };
        Plan::new(Work::Settings(vec![setting]))
    }

    #[test]
    fn a_setting_that_there_is_none_of_and_a_value_it_does_not_take_are_refused() {
        for (key, value) in [
            ("time.format", "24"),
            ("sign-in.password", "off"),
            ("Time.Zone", "UTC"),
            ("time.automatic", "yes"),
            ("developers.allow", "On"),
            ("power.sleep", "0"),
            ("power.sleep", "86401"),
            ("power.sleep", "0600"),
            ("power.sleep", "+600"),
            ("power.lid-close", "shut-down"),
            ("copies.daily", "367"),
            ("reader.rate", "79"),
            ("time.zone", "-UTC"),
            ("time.zone", "/etc/passwd"),
            ("time.zone", "a/../b"),
        ] {
            let refused = look(&sets(key, value), "Settings", |_| None).err();
            assert!(matches!(refused, Some(Refused::Unclear(_))), "{key} {value}: {refused:?}");
        }
    }

    #[test]
    fn the_prompt_names_all_that_a_plan_does_and_who_asks() {
        let setting = |key: &str, value: &str| Setting { key: key.into(), value: value.into() };
        let plan = Plan::new(Work::Settings(vec![
            setting("time.zone", "Europe/Berlin"),
            setting("power.sleep", "900"),
            setting("power.screen-off", "off"),
            setting("developers.allow", "on"),
        ]));
        let look = look(&plan, "Settings", |_| None).unwrap();
        assert_eq!(look.words.heading, "Change 4 settings of this computer?");
        assert_eq!(
            look.words.what,
            [
                "Time zone: Europe/Berlin",
                "Go to sleep: after 15 minutes",
                "Turn the screen off: never",
                "Everyone may start apps that nobody checked: on",
            ]
        );
        assert_eq!(look.words.places, ["“Settings” asks for it"]);
        assert_eq!(look.words.warnings, [FOR_EVERYONE]);
        assert_eq!(look.commands[0], ["timedatectl", "set-timezone", "Europe/Berlin"]);
        assert_eq!(look.commands[3], ["bundle", "develop", "--allow", "on"]);
        assert_eq!(look.commands.len(), 4);
    }

    /// A person who reads the new value alone may not know that it is another.
    #[test]
    fn the_prompt_says_what_a_setting_was_beside_what_it_becomes() {
        let line = |key, value, now| {
            let look = look(&sets(key, value), "Settings", now).unwrap();
            look.words.what[0].clone()
        };
        let us = |_: &str| Some("us".to_owned());
        assert_eq!(line("keyboard.layout", "de", us), "Keyboard layout: English (US) to German");
        assert_eq!(line("keyboard.layout", "mine", us), "Keyboard layout: English (US) to mine");
        assert_eq!(line("keyboard.layout", "us", us), "Keyboard layout: English (US)");
        let quarter = |_: &str| Some("900".to_owned());
        assert_eq!(line("power.sleep", "off", quarter), "Go to sleep: after 15 minutes to never");
        // What it takes for none of its values, it does not say.
        let odd = |_: &str| Some("whenever".to_owned());
        assert_eq!(line("power.sleep", "off", odd), "Go to sleep: never");
        // The new value is never what is cut.
        let long = |_: &str| Some("x".repeat(PLAN_WORDS_MAX));
        assert_eq!(line("time.zone", "UTC", long), "Time zone: UTC");
    }

    #[test]
    fn a_service_is_named_as_it_is_and_is_the_only_word_from_outside() {
        for act in [
            ServiceAct::Start,
            ServiceAct::Stop,
            ServiceAct::Restart,
            ServiceAct::Enable,
            ServiceAct::Disable,
        ] {
            let plan = Plan::new(Work::Service { name: "sshd".into(), act });
            let look = look(&plan, "Settings", |_| None).unwrap();
            assert!(look.words.heading.contains("“sshd”"), "{}", look.words.heading);
            assert_eq!(look.commands, [["service", "sshd", act.word()]]);
        }
        // A name that the prompt could not show whole is not asked about.
        let long = Plan::new(Work::Service { name: "x".repeat(41), act: ServiceAct::Stop });
        assert_eq!(look(&long, "Settings", |_| None).err(), Some(Refused::TooLong));
        // The command would do something else than the prompt says.
        for word in ["add", "check", "edit", "keep", "new", "remove", "secret", "try", "undo"] {
            let plan = Plan::new(Work::Service { name: word.into(), act: ServiceAct::Start });
            let refused = look(&plan, "Settings", |_| None).err();
            assert!(matches!(refused, Some(Refused::Unclear(_))), "{word}");
        }
    }

    #[test]
    fn every_setting_is_shown_whole_at_its_longest() {
        assert!(KEYS.is_sorted_by_key(|key| key.key));
        const { assert!(SETTINGS_MAX <= PLAN_WHAT_MOST) };
        for key in &KEYS {
            assert!(key.called.chars().count() + 2 + VALUE_MAX <= PLAN_WORDS_MAX, "{}", key.key);
            assert_eq!(key.sets.iter().filter(|word| **word == VALUE).count(), 1, "{}", key.key);
        }
    }
}
