// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the machine sets for sessiond: session.toml(5), the secure key
//! of prompt.toml(5), and the look of the machine's windowd.json(5),
//! which the sign-in screen takes (section 7.8 of the design).
//!
//! A mistake in a file costs its key alone, which keeps its default and
//! is said once in the log; a key sessiond does not know is said too,
//! and left in the file.

use std::path::Path;

use display::screen_link::{Look, Rest};
use serde_json::Value;
use settings_file::hours::{self, WallClock};

use crate::idle::Machine;
use crate::power::{AtSignIn, LidClose, Policy, PowerButton};

/// session.toml(5).
pub const SESSION: &str = "/system/settings/session.toml";

/// prompt.toml(5).
pub const PROMPT: &str = "/system/settings/console/prompt.toml";

/// The machine's windowd.json(5).
pub const WINDOWD: &str = "/system/settings/windowd.json";

/// The longest a time in session.toml may be, in seconds: a day.
const SECONDS_MOST: i64 = 86_400;

/// The most `battery-critical` may be, in percent: a battery with more is
/// warned of, and nothing else.
const CRITICAL_MOST: i64 = 20;

/// What the machine sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Whether the sign-in shows the people as tiles (`show-people`).
    pub show_people: bool,
    /// Who may shut down and restart at the sign-in.
    pub power_at_sign_in: AtSignIn,
    /// Whether only an administrator may change the power mode
    /// (`power-mode = "administrators"`).
    pub power_mode_for_administrators: bool,
    /// The idle times.
    pub idle: Machine,
    /// What the lid, the power button and an almost empty battery do.
    pub power: Policy,
    /// Whether the secure key must be pressed before a password is
    /// typed (`secure-key = "required"`).
    pub secure_key_required: bool,
    /// How the sign-in screen looks, but for its scheme where that goes by
    /// the time of day ([`Settings::look_now`]).
    look: Look,
    /// Whether it does, and the minutes of the day at which it is then the
    /// light one and the dark one.
    by_time: bool,
    light_hours: (u16, u16),
    /// The account whose session opens by itself at the boot
    /// (`auto-sign-in`), with no password.
    pub auto_sign_in: Option<String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            show_people: true,
            power_at_sign_in: AtSignIn::Anyone,
            power_mode_for_administrators: false,
            idle: Machine::default(),
            power: Policy::default(),
            secure_key_required: false,
            look: Look {
                scheme: "dark".into(),
                color: None,
                intensity: None,
                size: "normal".into(),
            },
            by_time: false,
            light_hours: (hours::LIGHT_FROM, hours::DARK_FROM),
            auto_sign_in: None,
        }
    }
}

impl Settings {
    /// The settings in the files, with what was wrong in them.
    pub fn read() -> (Settings, Vec<String>) {
        let text = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
        Settings::of(&text(SESSION), &text(PROMPT), &text(WINDOWD))
    }

    /// How the sign-in screen looks at this time of the day in the time
    /// zone that the link `localtime` leads to. No window server is there
    /// to say so, whose word on a session's screen it is.
    pub fn look_now(&self, localtime: &Path) -> Look {
        let mut look = self.look.clone();
        if self.by_time {
            // The screen is drawn at each minute, whenever that is.
            let light = WallClock::of(localtime).shows(self.light_hours, 0).now;
            look.scheme = String::from(if light { "light" } else { "dark" });
        }
        look
    }

    /// The settings in the texts of the three files.
    pub fn of(session: &str, prompt: &str, windowd: &str) -> (Settings, Vec<String>) {
        let mut settings = Settings::default();
        let mut problems = Vec::new();
        settings.session(session, &mut problems);
        settings.prompt(prompt, &mut problems);
        settings.windowd(windowd, &mut problems);
        (settings, problems)
    }

    fn session(&mut self, text: &str, problems: &mut Vec<String>) {
        let table: toml::Table = match text.parse() {
            Ok(table) => table,
            Err(err) => {
                problems.push(format!("{SESSION}: {}", err.to_string().trim().replace('\n', " ")));
                return;
            }
        };
        // A time of the screens may be 0, which is never; a session's
        // longest time may not.
        let seconds =
            |key: &str, value: &toml::Value, least: i64, problems: &mut Vec<String>| match value
                .as_integer()
                .filter(|s| (least..=SECONDS_MOST).contains(s))
            {
                Some(seconds) => u32::try_from(seconds).ok(),
                None => {
                    problems.push(format!(
                        "{SESSION}: {key}: not seconds from {least} to {SECONDS_MOST}"
                    ));
                    None
                }
            };
        for (key, value) in &table {
            match key.as_str() {
                "show-people" => match value.as_bool() {
                    Some(show) => self.show_people = show,
                    None => problems.push(format!("{SESSION}: show-people: not true or false")),
                },
                "power-at-sign-in" => match value.as_str() {
                    Some("anyone") => self.power_at_sign_in = AtSignIn::Anyone,
                    Some("administrators") => self.power_at_sign_in = AtSignIn::Administrators,
                    _ => problems.push(format!(
                        "{SESSION}: power-at-sign-in: not \"anyone\" or \"administrators\""
                    )),
                },
                "power-mode" => match value.as_str() {
                    Some("anyone") => self.power_mode_for_administrators = false,
                    Some("administrators") => self.power_mode_for_administrators = true,
                    _ => problems.push(format!(
                        "{SESSION}: power-mode: not \"anyone\" or \"administrators\""
                    )),
                },
                "lock-after-most" => self.idle.lock_after_most = seconds(key, value, 1, problems),
                "screen-off" => {
                    if let Some(s) = seconds(key, value, 0, problems) {
                        self.idle.screen_off = s;
                    }
                }
                "sign-in-screen-off" => {
                    if let Some(s) = seconds(key, value, 0, problems) {
                        self.idle.sign_in_screen_off = s;
                    }
                }
                // authd checks the account again when it is asked to
                // open its session (SES-104).
                "auto-sign-in" => match value.as_str() {
                    Some(name) if accounts::check_name(name).is_ok() => {
                        self.auto_sign_in = Some(name.to_owned());
                    }
                    _ => problems.push(format!("{SESSION}: auto-sign-in: not an account's name")),
                },
                "screen-off-on-battery" => {
                    if let Some(s) = seconds(key, value, 0, problems) {
                        self.idle.screen_off_on_battery = s;
                    }
                }
                "sleep" => {
                    if let Some(s) = seconds(key, value, 0, problems) {
                        self.idle.sleep = s;
                    }
                }
                "sleep-on-battery" => {
                    if let Some(s) = seconds(key, value, 0, problems) {
                        self.idle.sleep_on_battery = s;
                    }
                }
                other if self.power(other, value, problems) => {}
                other => problems.push(format!("{SESSION}: {other}: no such key")),
            }
        }
    }

    /// Takes `value` for `key` if it is about the lid, the power button or
    /// an almost empty battery; returns whether it is.
    fn power(&mut self, key: &str, value: &toml::Value, problems: &mut Vec<String>) -> bool {
        let power = &mut self.power;
        let word = value.as_str().unwrap_or_default();
        let wrong = match key {
            "lid-close" | "lid-close-on-battery" => match LidClose::of(word) {
                Some(lid) if key == "lid-close" => return set(&mut power.lid_close, lid),
                Some(lid) => return set(&mut power.lid_close_on_battery, lid),
                None => "not \"sleep\", \"lock\" or \"nothing\"",
            },
            "power-button" => match PowerButton::of(word) {
                Some(button) => return set(&mut power.button, button),
                None => "not \"shut-down\", \"sleep\" or \"nothing\"",
            },
            "battery-critical" => {
                let percent = value.as_integer().filter(|p| (0..=CRITICAL_MOST).contains(p));
                match percent.and_then(|percent| u8::try_from(percent).ok()) {
                    Some(percent) => return set(&mut power.critical, percent),
                    None => "not a percent from 0 to 20",
                }
            }
            "battery-critical-does" => match Rest::of(word) {
                Some(rest) => return set(&mut power.at_critical, rest),
                None => "not \"shut-down\" or \"sleep\"",
            },
            _ => return false,
        };
        problems.push(format!("{SESSION}: {key}: {wrong}"));
        true
    }

    fn prompt(&mut self, text: &str, problems: &mut Vec<String>) {
        // consoled says what else is wrong in the file.
        let Ok(table) = text.parse::<toml::Table>() else { return };
        match table.get("secure-key").map(toml::Value::as_str) {
            Some(Some("required")) => self.secure_key_required = true,
            Some(Some("optional")) | None => {}
            Some(_) => {
                problems.push(format!("{PROMPT}: secure-key: not \"optional\" or \"required\""));
            }
        }
    }

    fn windowd(&mut self, text: &str, problems: &mut Vec<String>) {
        if text.trim().is_empty() {
            return;
        }
        let Ok(Value::Object(file)) = serde_json::from_str::<Value>(text) else {
            problems.push(format!("{WINDOWD}: not a JSON object: the sign-in looks as built in"));
            return;
        };
        let Some(Value::Object(look)) = file.get("look") else { return };
        // windowd says what is wrong in its own file: a value it would
        // not take keeps the default here too.
        if let Some(scheme) = look.get("theme").and_then(Value::as_str) {
            self.by_time = scheme == hours::BY_TIME;
            if ["dark", "light", "high-contrast"].contains(&scheme) {
                scheme.clone_into(&mut self.look.scheme);
            }
        }
        let time = |key| look.get(key).and_then(Value::as_str).and_then(hours::minute_of_day);
        let (light_from, dark_from) = self.light_hours;
        self.light_hours =
            (time("light_from").unwrap_or(light_from), time("dark_from").unwrap_or(dark_from));
        if let Some(color) = look.get("color").and_then(Value::as_str) {
            let named = !color.is_empty()
                && color.len() <= 32
                && color.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            let written = color.len() == 7
                && color.starts_with('#')
                && color[1..].bytes().all(|b| b.is_ascii_hexdigit());
            if named || written {
                self.look.color = Some(color.to_owned());
            }
        }
        if let Some(intensity) = look.get("intensity").and_then(Value::as_u64)
            && (15..=85).contains(&intensity)
        {
            self.look.intensity = u8::try_from(intensity).ok();
        }
        if let Some(size) = look.get("size").and_then(Value::as_str)
            && ["normal", "larger", "largest"].contains(&size)
        {
            size.clone_into(&mut self.look.size);
        }
    }
}

/// Sets `setting` to `value`; true, for a key that is taken.
fn set<T>(setting: &mut T, value: T) -> bool {
    *setting = value;
    true
}

#[cfg(test)]
mod known;
#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    #[test]
    fn no_files_are_the_defaults() {
        assert_eq!(Settings::of("", "", ""), (Settings::default(), Vec::new()));
        let defaults = Settings::default();
        assert!(defaults.show_people);
        assert_eq!(defaults.idle.screen_off, 600);
        assert_eq!(defaults.idle.sign_in_screen_off, 60);
        assert_eq!(defaults.idle.screen_off_on_battery, 300);
        assert_eq!(defaults.idle.lock_after_most, None);
    }

    #[test]
    fn each_key_is_read_and_a_mistake_costs_that_key_alone() {
        let session = "show-people = false\npower-at-sign-in = \"administrators\"\n\
                       lock-after-most = 0\nscreen-off = 0\nsign-in-screen-off = 30\n\
                       screen-off-on-battery = 240\nwallpaper = \"x\"\n";
        let (settings, problems) = Settings::of(session, "secure-key = \"required\"\n", "");
        assert!(!settings.show_people);
        assert_eq!(settings.power_at_sign_in, AtSignIn::Administrators);
        assert_eq!(settings.idle.lock_after_most, None);
        assert_eq!(settings.idle.screen_off, 0);
        assert_eq!(settings.idle.sign_in_screen_off, 30);
        assert_eq!(settings.idle.screen_off_on_battery, 240);
        assert!(settings.secure_key_required);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("lock-after-most: not seconds from 1"), "{problems:?}");
        assert!(problems[1].contains("wallpaper: no such key"), "{problems:?}");
        let (settings, problems) = Settings::of("show-people = ", "", "");
        assert!(settings.show_people);
        assert_eq!(problems.len(), 1);
        let (settings, problems) = Settings::of("auto-sign-in = \"ana\"\n", "", "");
        assert_eq!((settings.auto_sign_in.as_deref(), problems.len()), (Some("ana"), 0));
        let (settings, problems) = Settings::of("auto-sign-in = \"../root\"\n", "", "");
        assert_eq!((settings.auto_sign_in, problems.len()), (None, 1));
    }

    #[test]
    fn the_lid_the_button_and_the_battery_do_as_they_are_set() {
        let session = "sleep = 3600\nsleep-on-battery = 0\nlid-close = \"lock\"\n\
                       lid-close-on-battery = \"nothing\"\npower-button = \"sleep\"\n\
                       battery-critical = 5\nbattery-critical-does = \"sleep\"\n";
        let (settings, problems) = Settings::of(session, "", "");
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!((settings.idle.sleep, settings.idle.sleep_on_battery), (3600, 0));
        let power = Policy {
            lid_close: LidClose::Lock,
            lid_close_on_battery: LidClose::Nothing,
            button: PowerButton::Sleep,
            critical: 5,
            at_critical: Rest::Sleep,
        };
        assert_eq!(settings.power, power);
        let session = "lid-close = \"hibernate\"\nlid-close-on-battery = 1\npower-button = true\n\
                       battery-critical = 21\nbattery-critical-does = \"nothing\"\n";
        let (settings, problems) = Settings::of(session, "", "");
        assert_eq!((settings.power, problems.len()), (Policy::default(), 5), "{problems:?}");
    }

    #[test]
    fn the_sign_in_takes_the_machine_s_look() {
        let windowd = r#"{"look": {"name": "plum", "theme": "light", "color": "duke",
                          "intensity": 60, "size": "larger"}, "session": {"lock_after": 60}}"#;
        let (settings, problems) = Settings::of("", "", windowd);
        assert!(problems.is_empty());
        let look = &settings.look;
        assert_eq!(
            (look.scheme.as_str(), look.color.as_deref(), look.intensity, look.size.as_str()),
            ("light", Some("duke"), Some(60), "larger")
        );
        let odd = r#"{"look": {"theme": "dusk", "color": "no such!", "intensity": 90}}"#;
        let (settings, _) = Settings::of("", "", odd);
        assert_eq!(settings.look, Settings::default().look);
        assert_eq!(Settings::of("", "", "[1]").1.len(), 1);
    }

    #[test]
    fn a_look_that_goes_by_the_time_is_light_within_the_machine_s_hours_and_dark_outside() {
        let utc = Path::new("/nonexistent/localtime");
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        // An hour from now on, and an hour before.
        let hour = |hours: u64| {
            let minute = (since / 60 + hours * 60) % (24 * 60);
            format!("{:02}:{:02}", minute / 60, minute % 60)
        };
        let scheme = |theme: &str, light: String, dark: String| {
            let look = serde_json::json!({
                "theme": theme, "light_from": light, "dark_from": dark
            });
            let file = serde_json::json!({ "look": look }).to_string();
            let (settings, problems) = Settings::of("", "", &file);
            assert_eq!(problems, Vec::<String>::new());
            settings.look_now(utc).scheme
        };
        assert_eq!(scheme("by-time", hour(23), hour(1)), "light");
        assert_eq!(scheme("by-time", hour(1), hour(23)), "dark");
        assert_eq!(scheme("high-contrast", hour(23), hour(1)), "high-contrast");
        // A time that is none keeps the one as built.
        let (settings, _) = Settings::of("", "", r#"{"look": {"light_from": "7 AM"}}"#);
        assert_eq!(settings.light_hours, (hours::LIGHT_FROM, hours::DARK_FROM));
    }
}
