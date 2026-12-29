// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What windowd.json(5) holds, for a program that shows and changes it:
//! the keys, what each takes and what it is as built.
//!
//! The window server reads the file with its own types and says what is
//! wrong in it. This is the list that Settings has its controls from: a
//! value that is wrong here is passed over in silence, as the window
//! server said it, and the setting is as it was before the file. A test
//! of the window server's holds the two together.
//!
//! The system's file may have `fixed`, the keys that it alone sets
//! ([`Windows::is_fixed`]), as desktop.json(5) has.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use desktop_keys::Table;
use serde_json::{Value, json};

use crate::desktop::{Whose, names_a_launcher};
use crate::hours::{BY_TIME, minute_of_day};
use crate::keys::DesktopKeys;
use crate::{Reading, object_of, read};

/// The key of the person's own file that names what their desktop starts
/// with. It is nobody's in the system's file, so no file fixes it.
const AT_SIGN_IN: &str = "at_sign_in";

/// The system's settings.
pub const SYSTEM: &str = "/system/settings/windowd.json";

/// The person's own, below their home folder.
pub const PERSONAL: &str = ".config/windowd.json";

/// The folder that pictures of the screen are saved in unless the person sets
/// another (`picture_folder`).
pub const PICTURE_FOLDER: &str = "~/pictures/screenshots";

/// The color filter that Settings lists first, which the switch of the color
/// filters turns on where none was chosen.
pub const FIRST_FILTER: &str = "red-green";

/// What a key takes, with what it is as built.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Takes {
    /// True or false.
    Flag(bool),
    /// A whole number.
    Whole {
        /// As built.
        built: u32,
        /// The least and the most.
        range: (u32, u32),
        /// How far apart the values of its control are.
        step: u32,
    },
    /// A number.
    Number {
        /// As built.
        built: f64,
        /// The least and the most.
        range: (f64, f64),
        /// How far apart the values of its control are.
        step: f64,
    },
    /// One of these words, the first of which is as built.
    Word(&'static [&'static str]),
    /// A time of the day, "HH:MM" on the 24-hour clock, with this one as
    /// built.
    Time(&'static str),
    /// The full path of a folder, as [`names_a_folder`] has it, with this one
    /// as built.
    Folder(&'static str),
    /// Something else, which the window server alone checks. As built the
    /// key is not in the file.
    Else,
}

impl Takes {
    /// What the key is as built; null for one that is not in the file.
    #[must_use]
    pub fn built(self) -> Value {
        match self {
            Takes::Flag(built) => json!(built),
            Takes::Whole { built, .. } => json!(built),
            Takes::Number { built, .. } => json!(built),
            Takes::Word(words) => json!(words.first()),
            Takes::Time(built) | Takes::Folder(built) => json!(built),
            Takes::Else => Value::Null,
        }
    }

    /// Whether the key takes `value`.
    #[must_use]
    pub fn takes(self, value: &Value) -> bool {
        match self {
            Takes::Flag(_) => value.is_boolean(),
            Takes::Whole { range: (least, most), .. } => {
                value.as_u64().is_some_and(|it| (least.into()..=most.into()).contains(&it))
            }
            Takes::Number { range: (least, most), .. } => {
                value.as_f64().is_some_and(|it| (least..=most).contains(&it))
            }
            Takes::Word(words) => value.as_str().is_some_and(|it| words.contains(&it)),
            Takes::Time(_) => value.as_str().and_then(minute_of_day).is_some(),
            Takes::Folder(_) => value.as_str().is_some_and(names_a_folder),
            Takes::Else => true,
        }
    }
}

/// Whether `folder` names a folder in full: from the top, or from the
/// person's home folder with `~/`. It is no longer than a path may be, and
/// what is said of it holds no control character.
#[must_use]
pub fn names_a_folder(folder: &str) -> bool {
    let whole = folder.starts_with('/') || folder.starts_with("~/");
    whole && folder.len() < libc::PATH_MAX as usize && !folder.contains(char::is_control)
}

const fn whole(built: u32, range: (u32, u32), step: u32) -> Takes {
    Takes::Whole { built, range, step }
}

/// How fast a pointer or a scroll goes: 2 to this power times as fast as
/// built.
const SPEED: Takes = Takes::Number { built: 0.0, range: (-1.0, 1.0), step: 0.1 };

/// Every key but `fixed`, by its name: `GROUP.KEY`, or a word for a group
/// that is changed as one. The window server reads no other, and
/// windowd.json(5) has them in this order.
pub const KEYS: &[(&str, Takes)] = &[
    ("screens", Takes::Else),
    ("layouts", Takes::Else),
    ("title_bars.apps", Takes::Word(&["decide", "full"])),
    ("title_bars.full", Takes::Else),
    ("title_bars.shared", Takes::Else),
    ("windows.snap_bar", Takes::Flag(true)),
    ("windows.picker", Takes::Flag(true)),
    ("windows.assist", Takes::Flag(true)),
    ("windows.groups", Takes::Flag(true)),
    ("windows.shake", Takes::Flag(false)),
    ("windows.corner", Takes::Word(&["off", "spread", "overview", "desktop"])),
    ("windows.desktops_together", Takes::Flag(false)),
    ("windows.keep_desktops", Takes::Flag(true)),
    ("previews.hidden", Takes::Else),
    ("capture.kept_out", Takes::Else),
    ("look.name", Takes::Else),
    ("look.theme", Takes::Word(&["dark", "light", "high-contrast", BY_TIME])),
    ("look.light_from", Takes::Time("07:00")),
    ("look.dark_from", Takes::Time("19:00")),
    ("look.color", Takes::Else),
    ("look.intensity", whole(42, (15, 85), 1)),
    ("look.frame", Takes::Word(&["basic", "glass"])),
    ("look.size", Takes::Word(&["normal", "larger", "largest"])),
    ("look.motion", Takes::Word(&["full", "reduced"])),
    ("look.transparency", Takes::Word(&["full", "reduced"])),
    ("look.time", Takes::Word(&["usual", "longer"])),
    ("look.cursor", Takes::Word(&["visual", "logical"])),
    ("look.style", Takes::Word(&["horizon", "zenith", "quadrant", "meridian"])),
    ("locale.languages", Takes::Else),
    ("locale.formats", Takes::Else),
    ("locale.measurement", Takes::Word(&["metric", "us", "uk"])),
    ("locale.temperature", Takes::Word(&["celsius", "fahrenheit"])),
    ("locale.apps", Takes::Else),
    ("region.formats", Takes::Else),
    ("region.hours", Takes::Else),
    ("region.date", Takes::Else),
    ("region.first_day", Takes::Else),
    ("pointer.speed", SPEED),
    ("pointer.main_button", Takes::Word(&["left", "right"])),
    ("pointer.double_click_ms", whole(500, (100, 2000), 50)),
    ("pointer.set", Takes::Else),
    ("pointer.size", whole(32, (24, 64), 4)),
    ("pointer.color", Takes::Word(&["white", "black", "yellow"])),
    ("pointer.middle_click_paste", Takes::Flag(false)),
    ("pointer.locate", Takes::Flag(false)),
    ("touchpad.enabled", Takes::Word(&["on", "off", "off-with-mouse"])),
    ("touchpad.speed", SPEED),
    ("touchpad.tap", Takes::Flag(true)),
    ("touchpad.three_finger_tap", Takes::Word(&["middle", "off"])),
    ("touchpad.tap_drag_lock", Takes::Flag(false)),
    ("touchpad.click", Takes::Word(&["both", "fingers", "areas"])),
    ("touchpad.scroll_speed", SPEED),
    ("touchpad.natural_scroll", Takes::Flag(false)),
    ("touchpad.palm", Takes::Word(&["normal", "off", "strict"])),
    ("touchpad.gestures", Takes::Flag(true)),
    ("trackpoint.speed", SPEED),
    ("trackpoint.middle_scroll", Takes::Flag(true)),
    ("keyboard.repeat_delay_ms", whole(250, (100, 2000), 50)),
    ("keyboard.repeat_rate", whole(30, (1, 100), 1)),
    ("keyboard.sticky_keys", Takes::Flag(false)),
    ("keyboard.slow_keys", Takes::Flag(false)),
    ("keyboard.slow_keys_delay_ms", whole(300, (100, 2000), 50)),
    ("keyboard.mouse_keys", Takes::Flag(false)),
    ("keyboard.mouse_keys_speed", whole(600, (100, 4000), 100)),
    ("keyboard.mouse_keys_ramp_ms", whole(1500, (0, 5000), 100)),
    ("keys.changed", Takes::Else),
    ("keys.own", Takes::Else),
    ("keys.apps", Takes::Else),
    (
        "notifications.position",
        Takes::Word(&["top-right", "top-left", "bottom-right", "bottom-left"]),
    ),
    ("notifications.timeout_seconds", whole(5, (1, 60), 1)),
    ("reader.mark", Takes::Flag(true)),
    (
        "colors.filter",
        Takes::Word(&[
            "none",
            "inverted",
            "grayscale",
            "inverted-grayscale",
            "red-green",
            "red-green-weak-red",
            "blue-yellow",
        ]),
    ),
    ("colors.strength", whole(100, (0, 100), 5)),
    ("colors.on", Takes::Flag(true)),
    ("tint.on", Takes::Flag(false)),
    ("tint.warmth", whole(50, (0, 100), 5)),
    ("tint.from", Takes::Else),
    ("tint.to", Takes::Else),
    ("magnifier.on", Takes::Flag(false)),
    ("magnifier.percent", whole(200, (100, 1600), 25)),
    ("magnifier.step", Takes::Else),
    ("magnifier.shape", Takes::Word(&["screen", "lens"])),
    ("magnifier.lens", Takes::Else),
    ("magnifier.follow", Takes::Else),
    ("magnifier.pointer", Takes::Word(&["edge", "centered"])),
    ("magnifier.smooth", Takes::Flag(true)),
    ("session.lock_after", whole(300, (0, 86400), 60)),
    ("session.lock_on_lid", Takes::Flag(true)),
    ("session.shell", Takes::Flag(true)),
    ("picture_folder", Takes::Folder(PICTURE_FOLDER)),
    ("picture_pointer", Takes::Flag(false)),
    ("picture_shadow", Takes::Flag(false)),
    ("picture_stays", Takes::Flag(false)),
    ("picture_as_last", Takes::Flag(false)),
    ("global_shortcuts", Takes::Else),
    (AT_SIGN_IN, Takes::Else),
];

/// What the key `key` takes, if there is one.
#[must_use]
pub fn takes(key: &str) -> Option<Takes> {
    KEYS.iter().find(|(name, _)| *name == key).map(|(_, takes)| *takes)
}

/// The most keys of the person's own: more than a keyboard has room for in a
/// person's mind, and few enough to look a press up among.
pub const OWN_MOST: usize = 64;

/// The most bytes of the ID of a launcher's task, or of a page of Settings.
const TASK_MOST: usize = 128;

/// A key that the person gave to an app of their choice (`keys.own`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnKey {
    /// The keys, as `Super+J`, or no text for none.
    pub keys: String,
    /// The ID of the launcher they start.
    pub launcher: String,
    /// The ID of its task, if they start one.
    pub task: Option<String>,
}

/// The keys that `value`, the setting `key`, gives to apps, each at its
/// place in the list: none for an entry that is wrong, which is said in
/// `reading`. The place is what the window server tells desktopd(8).
pub(crate) fn own_keys(
    reading: &mut Reading<'_>,
    key: &str,
    value: &Value,
) -> Option<Vec<Option<OwnKey>>> {
    let Some(list) = value.as_array() else {
        reading.complain(key, "is not a list of keys with what they open");
        return None;
    };
    if list.len() > OWN_MOST {
        reading.complain(key, format_args!("has more than {OWN_MOST} keys"));
    }
    let own = |entry: &Value| {
        let text = |name: &str| entry.get(name).and_then(Value::as_str);
        let launcher = text("launcher").filter(|id| names_a_launcher(id))?;
        let task = entry.get("task").is_none_or(|task| {
            let id = task.as_str().unwrap_or_default();
            !id.is_empty() && id.len() <= TASK_MOST && !id.chars().any(char::is_control)
        });
        let keys = text("keys").filter(|_| task)?.to_owned();
        Some(OwnKey { keys, launcher: launcher.to_owned(), task: text("task").map(str::to_owned) })
    };
    let entries = list.iter().take(OWN_MOST).map(|entry| {
        // A misspelled "task" would start the app without it, unsaid.
        let names = entry.as_object().into_iter().flat_map(|entry| entry.keys());
        for name in names.filter(|name| !["keys", "launcher", "task"].contains(&name.as_str())) {
            reading.complain(key, format_args!("has {name:?}, which is no part of a key"));
        }
        let own = own(entry);
        if own.is_none() {
            let like = r#"{"keys": "Super+J", "launcher": "terminal"}"#;
            reading.complain(key, format_args!("has {entry}, not a key such as {like}"));
        }
        own
    });
    Some(entries.collect())
}

/// Lays `value` over what `under` has: an object key by key, as the entries
/// of `screens` and of `global_shortcuts` are, and anything else in its
/// place.
fn lay_over(under: &mut Value, value: &Value) {
    match (under, value) {
        (Value::Object(under), Value::Object(over)) => {
            for (key, value) in over {
                lay_over(under.entry(key.clone()).or_insert(Value::Null), value);
            }
        }
        (under, value) => under.clone_from(value),
    }
}

/// The settings of the two files, by their keys.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Windows {
    values: BTreeMap<&'static str, Value>,
    keys: DesktopKeys,
    fixed: BTreeSet<String>,
}

impl Windows {
    /// The settings of the system's file `system` with the person's
    /// `personal` laid over them. A file that is not there, or that does
    /// not read, leaves them as they are.
    #[must_use]
    pub fn read(system: &Path, personal: Option<&Path>) -> Windows {
        let mut windows = Windows::default();
        for (file, whose) in [(Some(system), Whose::System), (personal, Whose::Person)] {
            if let Some(text) = file.and_then(|file| read(file).ok().flatten()) {
                windows.lay(&text, whose);
            }
        }
        windows
    }

    /// Lays the settings of `text` over these: `whose` says if it is the
    /// system's file or the person's.
    pub fn lay(&mut self, text: &str, whose: Whose) {
        let Ok(mut root) = object_of("", text) else { return };
        let fixed = root.remove("fixed");
        if whose == Whose::System
            && let Some(fixed) = fixed
        {
            self.fixed.extend(fixed_keys(&mut Reading::new(""), &fixed));
        }
        for (name, takes) in KEYS {
            let value = match name.split_once('.') {
                Some((group, within)) => root.get(group).and_then(|group| group.get(within)),
                None => root.get(*name),
            };
            let Some(value) = value.filter(|value| takes.takes(value)) else { continue };
            if whose == Whose::System || !self.is_fixed(name) {
                let reading = &mut Reading::new("");
                let is_laid = match *name {
                    "keys.changed" => self.keys.lay_changed(reading, name, value),
                    "keys.own" => self.keys.lay_own(reading, name, value),
                    "keys.apps" => self.keys.lay_apps(reading, name, value),
                    _ => true,
                };
                if !is_laid {
                    continue;
                }
                lay_over(self.values.entry(name).or_insert(Value::Null), value);
            }
        }
    }

    /// The setting `key` as a file would have it; null for one that neither
    /// has and that is nothing as built.
    #[must_use]
    pub fn value(&self, key: &str) -> Value {
        let built = || takes(key).map_or(Value::Null, Takes::built);
        self.values.get(key).cloned().unwrap_or_else(built)
    }

    /// What the person set of the desktop's keys.
    #[must_use]
    pub fn keys(&self) -> &DesktopKeys {
        &self.keys
    }

    /// The desktop's keys with the person's changes and their own in them:
    /// the table that the window server looks a press up in, which says what
    /// is wrong in the files.
    #[must_use]
    pub fn key_table(&self) -> Table {
        self.keys.table().0
    }

    /// Whether the system's file fixes `key`, by its name or with its
    /// group: the person's does not change it, so a program offers no
    /// change of it.
    #[must_use]
    pub fn is_fixed(&self, key: &str) -> bool {
        fixes(&self.fixed, key)
    }
}

/// Whether `name` can be fixed: a key, or a group with every key in it.
fn can_be_fixed(name: &str) -> bool {
    let is_group = |key: &str| key.split_once('.').is_some_and(|(group, _)| group == name);
    name != AT_SIGN_IN && KEYS.iter().any(|(key, _)| *key == name || is_group(key))
}

/// The keys and the groups that `value`, the system's file's `fixed`, says
/// are its alone. What is neither is said in `reading`.
pub fn fixed_keys(reading: &mut Reading<'_>, value: &Value) -> BTreeSet<String> {
    reading.fixed(value, can_be_fixed, "session.lock_after")
}

/// Whether `fixed`, of [`fixed_keys`], has `key` or the group it is in. A
/// key within an entry of a group, as `screens.DP-1.scale`, is its group's.
#[must_use]
pub fn fixes(fixed: &BTreeSet<String>, key: &str) -> bool {
    let group = key.split_once('.').map(|(group, _)| group);
    fixed.contains(key) || group.is_some_and(|group| fixed.contains(group))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_is_no_part_of_a_key_of_one_s_own_is_said_and_the_key_kept() {
        let mut reading = Reading::new("personal");
        let value = json!([{"keys": "Super+J", "launcher": "terminal", "tsak": "new"}]);
        let own = own_keys(&mut reading, "keys.own", &value).expect("a list");
        assert_eq!(own[0].as_ref().map(|own| &own.launcher[..]), Some("terminal"));
        let said = "personal: `keys.own` has \"tsak\", which is no part of a key";
        assert_eq!(reading.into_wrong(), [said]);
    }

    #[test]
    fn a_key_is_the_person_s_then_the_system_s_then_as_built() {
        let mut windows = Windows::default();
        assert_eq!(windows.value("look.theme"), "dark");
        windows.lay(r#"{"look": {"theme": "light"}, "pointer": {"speed": 0.5}}"#, Whose::System);
        windows.lay(r#"{"look": {"theme": "high-contrast"}}"#, Whose::Person);
        assert_eq!(windows.value("look.theme"), "high-contrast");
        assert_eq!(windows.value("pointer.speed"), 0.5);
        assert_eq!((windows.value("screens"), windows.value("sun")), (Value::Null, Value::Null));
    }

    #[test]
    fn what_a_key_does_not_take_is_passed_over() {
        let mut windows = Windows::default();
        windows.lay(
            r#"{"look": {"theme": "pink", "light_from": "7 AM"}, "keyboard": {"repeat_delay_ms": 99}, "pointer": 3}"#,
            Whose::Person,
        );
        windows.lay("no settings", Whose::Person);
        assert_eq!(windows, Windows::default());
    }

    #[test]
    fn a_key_the_system_fixes_is_as_the_system_has_it() {
        let mut windows = Windows::default();
        let fixed = r#"{"fixed": ["pointer.speed", "sun"], "pointer": {"speed": 0.5}}"#;
        windows.lay(fixed, Whose::System);
        let own =
            r#"{"fixed": ["look.theme"], "pointer": {"speed": 1}, "look": {"theme": "light"}}"#;
        windows.lay(own, Whose::Person);
        assert_eq!(windows.value("pointer.speed"), 0.5);
        assert_eq!(windows.value("look.theme"), "light");
        assert!(windows.is_fixed("pointer.speed"));
        assert!(!windows.is_fixed("look.theme") && !windows.is_fixed("sun"));
    }

    #[test]
    fn an_object_is_laid_key_by_key_and_a_list_takes_the_place_of_the_other() {
        let mut windows = Windows::default();
        let system = r#"{"screens": {"a": {"scale": 2, "turn": 90}},
            "keys": {"changed": {"clear": "Super+J"}, "own": [1]}}"#;
        windows.lay(system, Whose::System);
        let own = r#"{"screens": {"a": {"scale": 1}, "b": {}},
            "keys": {"changed": {"lock": ""}, "own": []}}"#;
        windows.lay(own, Whose::Person);
        assert_eq!(windows.value("screens"), json!({"a": {"scale": 1, "turn": 90}, "b": {}}));
        assert_eq!(windows.value("keys.changed"), json!({"clear": "Super+J", "lock": ""}));
        assert_eq!(windows.value("keys.own"), json!([]));
    }

    #[test]
    fn an_own_key_that_is_wrong_is_said_and_the_others_keep_their_places() {
        let list = json!([{"keys": "Super+J", "launcher": "terminal", "task": "x"},
            {"keys": "Super+F9"}, {"keys": 3, "launcher": "help"},
            {"keys": "F9", "launcher": "own/backup-photos"},
            {"keys": "F9", "launcher": "help", "task": ""}, {"keys": "F9", "launcher": "a/b/c"}]);
        let mut reading = Reading::new("f");
        let own = own_keys(&mut reading, "keys.own", &list).unwrap();
        assert_eq!(
            own.iter().map(Option::is_some).collect::<Vec<_>>(),
            [true, false, false, true, false, false]
        );
        let first = own[0].clone().unwrap();
        assert_eq!((&first.keys[..], &first.launcher[..]), ("Super+J", "terminal"));
        assert_eq!(first.task.as_deref(), Some("x"));
        let wrong = reading.into_wrong();
        assert_eq!(wrong.len(), 4);
        assert_eq!(
            wrong[0],
            "f: `keys.own` has {\"keys\":\"Super+F9\"}, not a key such as {\"keys\": \
             \"Super+J\", \"launcher\": \"terminal\"}"
        );
        let many = json!(vec![list[0].clone(); OWN_MOST + 1]);
        let mut reading = Reading::new("f");
        assert_eq!(own_keys(&mut reading, "keys.own", &many).unwrap().len(), OWN_MOST);
        assert_eq!(reading.into_wrong(), ["f: `keys.own` has more than 64 keys"]);
        let mut windows = Windows::default();
        windows.lay(&json!({ "keys": { "own": list } }).to_string(), Whose::Person);
        assert_eq!(windows.keys().own(), own);
    }

    #[test]
    fn the_keys_show_as_the_window_server_has_them() {
        let mut windows = Windows::default();
        let system = r#"{"keys": {"changed": {"clear": "Super+J"},
            "own": [{"keys": "Super+F9", "launcher": "help"}]}}"#;
        windows.lay(system, Whose::System);
        let personal = r#"{"keys": {"changed": {"clear": "E", "lock": "Super+Y"}, "own": "none"}}"#;
        windows.lay(personal, Whose::Person);
        let table = windows.key_table();
        assert_eq!(table.shown("clear").as_deref(), Some("Super+J"));
        assert_eq!(table.shown("lock").as_deref(), Some("Super+Y"));
        assert_eq!(
            (windows.keys().own().len(), windows.value("keys.own")[0]["launcher"].as_str()),
            (1, Some("help"))
        );
    }

    #[test]
    fn a_group_that_is_fixed_fixes_each_key_in_it() {
        let mut windows = Windows::default();
        let fixed = r#"{"fixed": ["region", "screens", "at_sign_in", "global"],
            "region": {"hours": "24"}}"#;
        windows.lay(fixed, Whose::System);
        windows.lay(r#"{"region": {"hours": "12"}, "screens": {"a": {}}}"#, Whose::Person);
        assert_eq!(
            (windows.value("region.hours"), windows.value("screens")),
            ("24".into(), Value::Null)
        );
        for key in ["region", "region.date", "screens", "screens.DP-1.scale"] {
            assert!(windows.is_fixed(key), "{key}");
        }
        for key in ["at_sign_in", "global_shortcuts", "layouts", "look.theme"] {
            assert!(!windows.is_fixed(key), "{key}");
        }
    }

    #[test]
    fn the_keys_are_those_of_windowd_json_5() {
        let page = include_str!("../../../../docs/man/windowd.json.5.scd");
        // A key's own lines begin with its name between stars; two keys
        // that belong together share a line. `<` begins what stands for a
        // name of the person's.
        let terms = page.lines().filter(|line| line.starts_with('*') && line.ends_with('*'));
        let names = terms.flat_map(|line| line.split(", ")).map(|name| name.trim_matches('*'));
        let is_group =
            |group: &str| KEYS.iter().any(|(key, _)| key.split('.').next() == Some(group));
        let mut documented = BTreeSet::new();
        for name in names.filter(|name| is_group(name.split('.').next().unwrap_or_default())) {
            // A group that is changed as one has its entries' keys on the
            // page.
            let group = name.split('.').next().unwrap_or_default();
            documented.insert(if takes(group).is_some() { group } else { name });
        }
        documented.insert("layouts");
        assert!(page.contains("*layouts* is a list of layouts"));
        let keys: BTreeSet<&str> = KEYS.iter().map(|(key, _)| *key).collect();
        assert_eq!(documented, keys);
    }

    #[test]
    fn every_key_takes_what_it_is_as_built() {
        for (name, takes) in KEYS {
            assert!(takes.built().is_null() || takes.takes(&takes.built()), "{name}");
        }
    }
}
