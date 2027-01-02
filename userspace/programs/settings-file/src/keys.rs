// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person has set of the desktop's keys (`keys` in
//! windowd.json(5), ADR 1213): other keys for what a row of the table does,
//! and keys of their own that open an app.
//!
//! The window server, which acts on a press, and the programs that show a
//! key read the setting here alone, so that a key never shows as another
//! than the one that works. What can be said wrong of one entry is said as
//! its file is laid, and the entry is as it was before. That two have the
//! same keys shows only of all that is laid ([`DesktopKeys::table`]).

use std::collections::BTreeMap;

use desktop_keys::{For, Keys, Table, Why};
use serde_json::Value;

use crate::Reading;
use crate::windows::{OwnKey, own_keys};

/// The person's changes of the desktop's keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DesktopKeys {
    /// The keys for a row of the table, by its ID; no text for none.
    changed: BTreeMap<String, String>,
    /// The person's own, each at its place in their list, and none at that
    /// of an entry that is wrong.
    own: Vec<Option<OwnKey>>,
    /// The keys for apps' commands, by the bundle's ID and then the
    /// command's: every key the command is reached by, or none.
    apps: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}

/// The most apps and, for each, commands whose keys `keys.apps` changes.
const APPS_MOST: usize = 256;

/// The most keys of one command.
const KEYS_OF_ONE: usize = 4;

/// The most bytes of the ID of a bundle or a command, and of a key as
/// written.
const ID_MOST: usize = 128;
const WRITTEN_MOST: usize = 64;

/// Whether `text` can be the ID of a bundle or of a command: what the look
/// tells an app of it is a line of tabs, so nothing else is let through.
fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= ID_MOST
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

/// Why `written`, one key or a sequence of two chords, cannot be a key of an
/// app's command where the desktop's keys are those of `table`.
fn refused_for_an_app(table: &Table, written: &str) -> Option<String> {
    if written.len() > WRITTEN_MOST || desktop_keys::shortcut::parse_sequence(written).is_err() {
        return Some("which is no key".to_owned());
    }
    for (at, chord) in written.split_whitespace().enumerate() {
        // The first chord is taken wherever the app is, so it must be one
        // that nobody types; the one after it is read only after it.
        if at == 0
            && let Err(why) = For::App.keys(Some(chord))
        {
            return Some(why.to_string());
        }
        let Some(keys) = Keys::read(chord) else { return Some("which is no key".to_owned()) };
        if let Some(held) = table.holder(keys) {
            let by = held.row.map_or("one of the person's own", |row| row.id);
            return Some(format!("which `{by}` has"));
        }
    }
    None
}

impl DesktopKeys {
    /// Lays `value`, an object of rows' IDs and their keys, over these.
    /// What cannot be is said in `reading` of the setting `key`. Returns
    /// whether `value` is an object.
    pub fn lay_changed(&mut self, reading: &mut Reading<'_>, key: &str, value: &Value) -> bool {
        let Some(changes) = reading.object(key, value) else { return false };
        for (id, value) in changes {
            let key = format!("{key}.{id}");
            let Some(written) = value.as_str() else {
                reading.complain(&key, format_args!("is {value}, {}", Why::NoKeys));
                continue;
            };
            let (_, mistakes) = Table::new([(&id[..], written)]);
            // Whether another row has the keys is for all of the changes to
            // say.
            match mistakes.iter().find(|wrong| !matches!(wrong.why, Why::Taken(_))) {
                Some(wrong) => reading.complain(&key, format_args!("is {value}, {}", wrong.why)),
                None => {
                    self.changed.insert(id.clone(), written.to_owned());
                }
            }
        }
        true
    }

    /// Lays `value`, an object of bundles' IDs and, for each, of commands'
    /// IDs and the list of their keys, over these. What cannot be is said
    /// in `reading` of the setting `key`. Returns whether it is an object.
    pub fn lay_apps(&mut self, reading: &mut Reading<'_>, key: &str, value: &Value) -> bool {
        let Some(bundles) = reading.object(key, value) else { return false };
        for (bundle, value) in bundles {
            let key = format!("{key}.{}", bundle.escape_debug());
            if !is_id(bundle) || (self.apps.len() >= APPS_MOST && !self.apps.contains_key(bundle)) {
                reading.complain(&key, "is no app's ID, or one app too many");
                continue;
            }
            let Some(commands) = reading.object(&key, value) else { continue };
            for (command, value) in commands {
                let key = format!("{key}.{}", command.escape_debug());
                let listed = value.as_array().filter(|list| list.len() <= KEYS_OF_ONE);
                let written: Option<Vec<String>> = listed.and_then(|list| {
                    let text = |key: &Value| key.as_str().map(str::to_owned);
                    list.iter().map(text).collect()
                });
                let of = self.apps.entry(bundle.clone()).or_default();
                match written {
                    Some(written)
                        if is_id(command) && (of.len() < APPS_MOST || of.contains_key(command)) =>
                    {
                        of.insert(command.clone(), written);
                    }
                    _ => reading.complain(
                        &key,
                        format_args!(
                            "is not a command with a list of at most {KEYS_OF_ONE} keys \
                             such as [\"Ctrl+Alt+K\"]"
                        ),
                    ),
                }
            }
        }
        true
    }

    /// The keys of the commands of the app `bundle`, each with what of its
    /// keys can be had where the desktop's are those of `table`, and a line
    /// for each key that cannot. A command none of whose keys can be had
    /// keeps the keys it is built with; one with an empty list has none.
    #[must_use]
    pub fn app(&self, table: &Table, bundle: &str) -> (Vec<(&str, Vec<&str>)>, Vec<String>) {
        let mut wrong = Vec::new();
        let mut commands = Vec::new();
        for (command, written) in self.apps.get(bundle).into_iter().flatten() {
            let mut keys = Vec::new();
            for one in written {
                match refused_for_an_app(table, one) {
                    Some(why) => wrong.push(format!(
                        "`keys.apps.{bundle}.{command}` has \"{}\", {why}",
                        one.escape_debug()
                    )),
                    None => keys.push(one.as_str()),
                }
            }
            if written.is_empty() || !keys.is_empty() {
                commands.push((command.as_str(), keys));
            }
        }
        (commands, wrong)
    }

    /// The bundles' IDs whose commands have keys of the person's.
    pub fn apps(&self) -> impl Iterator<Item = &str> {
        self.apps.keys().map(String::as_str)
    }

    /// Has the person's own keys be those of the list `value`. What is no
    /// list, which is said in `reading` of the setting `key`, leaves them as
    /// they are. Returns whether it is one.
    pub fn lay_own(&mut self, reading: &mut Reading<'_>, key: &str, value: &Value) -> bool {
        let own = own_keys(reading, key, value);
        let is_list = own.is_some();
        self.own = own.unwrap_or_else(|| std::mem::take(&mut self.own));
        is_list
    }

    /// The keys the person gave to apps, by their places in the list. An
    /// entry that is wrong is none.
    #[must_use]
    pub fn own(&self) -> &[Option<OwnKey>] {
        &self.own
    }

    /// The changes, each a row's ID with its keys, or with no text for none.
    pub fn changed(&self) -> impl Iterator<Item = (&str, &str)> {
        self.changed.iter().map(|(id, keys)| (&id[..], &keys[..]))
    }

    /// The desktop's table with these in it, and a line for each that has
    /// no keys, as another has them or as they cannot be had.
    #[must_use]
    pub fn table(&self) -> (Table, Vec<String>) {
        let (mut table, mistakes) = Table::new(self.changed());
        let changed = mistakes.into_iter().map(|wrong| {
            format!("`keys.changed.{}` is \"{}\", {}", wrong.id, wrong.keys, wrong.why)
        });
        let mut wrong: Vec<String> = changed.collect();
        for (place, own) in (1..).zip(&self.own) {
            // One without keys keeps its place, for the person to give it
            // some later.
            let Some(OwnKey { keys, .. }) = own.as_ref().filter(|own| !own.keys.is_empty()) else {
                continue;
            };
            if let Err(why) = table.give_own(place, keys) {
                wrong.push(format!("`keys.own` has \"{keys}\", {why}"));
            }
        }
        (table, wrong)
    }
}

#[cfg(test)]
mod tests {
    /// What `value` lays of `keys.apps` for the app `org.example.a`, and
    /// what was said.
    fn apps_of(value: &Value) -> (Vec<(String, Vec<String>)>, Vec<String>) {
        let mut keys = DesktopKeys::default();
        let mut reading = Reading::new("personal");
        keys.lay_apps(&mut reading, "keys.apps", value);
        let mut said = reading.into_wrong();
        let (table, _) = keys.table();
        let (commands, wrong) = keys.app(&table, "org.example.a");
        said.extend(wrong);
        let owned = |(id, keys): (&str, Vec<&str>)| {
            (id.to_owned(), keys.into_iter().map(str::to_owned).collect())
        };
        (commands.into_iter().map(owned).collect(), said)
    }

    #[test]
    fn a_key_of_the_system_s_or_one_that_types_is_never_an_apps() {
        for key in ["Super+L", "Ctrl+Alt+Delete", "Alt+Tab", "a", "Shift+A", "Ctrl+K Super+L"] {
            let (commands, said) = apps_of(&json!({"org.example.a": {"do.it": [key]}}));
            assert_eq!(commands, [], "{key}");
            assert_eq!(said.len(), 1, "{key}: {said:?}");
        }
    }

    #[test]
    fn nonsense_in_the_keys_of_apps_is_said_and_passed_over() {
        let long = "x".repeat(4000);
        for value in [
            json!(3),
            json!({"org.example.a": 3}),
            json!({"org.example.a": {"do.it": "Ctrl+J"}}),
            json!({"org.example.a": {"do.it": [3]}}),
            json!({"org.example.a": {"do\tit": ["Ctrl+J"]}}),
            json!({"org\nexample": {"do.it": ["Ctrl+J"]}}),
            json!({"org.example.a": {"do.it": [long]}}),
            json!({"org.example.a": {"do.it": ["Ctrl+J", "Ctrl+J", "F2", "F3", "F4"]}}),
        ] {
            let (commands, said) = apps_of(&value);
            assert_eq!(commands, [], "{value}");
            assert!(!said.is_empty(), "{value}");
        }
    }

    #[test]
    fn a_command_keeps_the_keys_that_can_be_had_and_an_empty_list_is_none() {
        let value = json!({
            "org.example.a": {"do.it": ["Super+L", "Ctrl+J", "Ctrl+K Ctrl+C"], "no.keys": []},
            "org.example.b": {"other": ["Ctrl+O"]},
        });
        let (commands, said) = apps_of(&value);
        let want = [
            ("do.it".to_owned(), vec!["Ctrl+J".to_owned(), "Ctrl+K Ctrl+C".to_owned()]),
            ("no.keys".to_owned(), Vec::new()),
        ];
        assert_eq!(commands, want);
        assert_eq!(said.len(), 1, "{said:?}");
    }

    use desktop_keys::Keys;
    use serde_json::json;

    use super::*;

    /// The keys of the system's `keys` and the person's over them, with what
    /// is wrong in each.
    fn laid(system: &Value, personal: &Value) -> (DesktopKeys, Vec<String>) {
        let mut keys = DesktopKeys::default();
        let mut wrong = Vec::new();
        for (file, value) in [("system", system), ("personal", personal)] {
            let mut reading = Reading::new(file);
            if let Some(changed) = value.get("changed") {
                keys.lay_changed(&mut reading, "keys.changed", changed);
            }
            if let Some(own) = value.get("own") {
                keys.lay_own(&mut reading, "keys.own", own);
            }
            wrong.extend(reading.into_wrong());
        }
        (keys, wrong)
    }

    #[test]
    fn a_person_s_changes_are_laid_over_the_system_s_row_by_row() {
        let system = json!({"changed": {"clear": "Super+J", "lock": ""}});
        let (keys, wrong) = laid(&system, &json!({"changed": {"lock": "Super+D"}}));
        let (table, clashes) = keys.table();
        assert_eq!((wrong, clashes), (Vec::new(), Vec::new()));
        assert_eq!(table.shown("clear").as_deref(), Some("Super+J"));
        assert_eq!(table.shown("lock").as_deref(), Some("Super+D"));
    }

    #[test]
    fn a_change_that_cannot_be_is_said_and_the_row_is_as_the_file_before_has_it() {
        let system = json!({"changed": {"clear": "Super+J"}});
        let personal = json!({"changed": {"clear": "E", "spin": "Super+Q", "console": "",
            "card": 3, "super_menu": "Super+M"}});
        let (keys, wrong) = laid(&system, &personal);
        assert_eq!(keys.table().0.shown("clear").as_deref(), Some("Super+J"));
        assert_eq!(
            wrong,
            [
                "personal: `keys.changed.card` is 3, not a key such as \"Super+J\" or \"\"",
                "personal: `keys.changed.clear` is \"E\", which types: hold Ctrl, Alt or Super \
                 with it",
                "personal: `keys.changed.console` is \"\", for a key that cannot be changed",
                "personal: `keys.changed.spin` is \"Super+Q\", for a key the desktop does not know",
                "personal: `keys.changed.super_menu` is \"Super+M\", for a key that can only be \
                 turned off, with \"\"",
            ]
        );
    }

    #[test]
    fn what_is_no_list_leaves_the_own_keys_of_the_file_before() {
        let system = json!({"own": [{"keys": "Super+F9", "launcher": "help"}]});
        let (keys, wrong) = laid(&system, &json!({"own": "Super+F8", "changed": []}));
        assert_eq!(keys.own().len(), 1);
        assert_eq!(wrong.len(), 2);
    }

    #[test]
    fn an_own_key_without_keys_keeps_its_place_and_nothing_is_wrong_with_it() {
        let own = json!({"own": [{"keys": "", "launcher": "terminal"},
            {"keys": "Super+F9", "launcher": "help"}]});
        let (keys, wrong) = laid(&Value::Null, &own);
        let (table, clashes) = keys.table();
        assert_eq!((wrong, clashes), (Vec::new(), Vec::new()));
        let own = table.holder(Keys::read("Super+F9").unwrap()).unwrap();
        assert_eq!((own.row, own.number), (None, 2));
        assert_eq!(keys.own()[0].as_ref().unwrap().launcher, "terminal");
    }
}
