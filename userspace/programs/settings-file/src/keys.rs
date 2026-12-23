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

use desktop_keys::{Table, Why};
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
        let system = json!({"changed": {"clear": "Super+E", "lock": ""}});
        let (keys, wrong) = laid(&system, &json!({"changed": {"lock": "Super+D"}}));
        let (table, clashes) = keys.table();
        assert_eq!((wrong, clashes), (Vec::new(), Vec::new()));
        assert_eq!(table.shown("clear").as_deref(), Some("Super+E"));
        assert_eq!(table.shown("lock").as_deref(), Some("Super+D"));
    }

    #[test]
    fn a_change_that_cannot_be_is_said_and_the_row_is_as_the_file_before_has_it() {
        let system = json!({"changed": {"clear": "Super+E"}});
        let personal = json!({"changed": {"clear": "E", "spin": "Super+Q", "console": "",
            "card": 3, "super_menu": "Super+M"}});
        let (keys, wrong) = laid(&system, &personal);
        assert_eq!(keys.table().0.shown("clear").as_deref(), Some("Super+E"));
        assert_eq!(
            wrong,
            [
                "personal: `keys.changed.card` is 3, not a key such as \"Super+E\" or \"\"",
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
