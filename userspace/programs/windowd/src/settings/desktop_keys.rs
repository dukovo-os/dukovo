// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person has set of the desktop's keys (`keys` in
//! windowd.json(5), ADR 1213): other keys for what a row of the table does,
//! and keys of their own that open an app.
//!
//! What can be said wrong of one entry is said as its file is laid, and the
//! entry is as it was before. That two have the same keys shows only of all
//! that is laid ([`DesktopKeys::clashes`]).

use std::collections::BTreeMap;

use desktop_keys::{Table, Why};
use serde_json::Value;
use settings_file::Reading;
use settings_file::windows::own_keys;

/// The person's changes of the desktop's keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DesktopKeys {
    /// The keys for a row of the table, by its ID; no text for none.
    changed: BTreeMap<String, String>,
    /// The keys of the person's own, each at its place in their list, and
    /// none at that of an entry that is wrong.
    own: Vec<Option<String>>,
}

impl DesktopKeys {
    /// Lays `value`, an object of rows' IDs and their keys, over these.
    pub(super) fn lay_changed(&mut self, reading: &mut Reading<'_>, key: &str, value: &Value) {
        let Some(changes) = reading.object(key, value) else { return };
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
    }

    /// Has the person's own keys be those of the list `value`.
    pub(super) fn lay_own(&mut self, reading: &mut Reading<'_>, key: &str, value: &Value) {
        if let Some(own) = own_keys(reading, key, value) {
            self.own = own.into_iter().map(|own| own.map(|own| own.keys)).collect();
        }
    }

    /// The desktop's table with these in it, and a line for each that has
    /// no keys, as another has them or as they cannot be had.
    pub fn table(&self) -> (Table, Vec<String>) {
        let changes = self.changed.iter().map(|(id, keys)| (&id[..], &keys[..]));
        let (mut table, mistakes) = Table::new(changes);
        let changed = mistakes.into_iter().map(|wrong| {
            format!("`keys.changed.{}` is \"{}\", {}", wrong.id, wrong.keys, wrong.why)
        });
        let mut wrong: Vec<String> = changed.collect();
        for (place, keys) in (1..).zip(&self.own) {
            let Some(keys) = keys else { continue };
            if let Err(why) = table.give_own(place, keys) {
                wrong.push(format!("`keys.own` has \"{keys}\", {why}"));
            }
        }
        (table, wrong)
    }

    /// The lines of [`DesktopKeys::table`].
    pub(super) fn clashes(&self) -> Vec<String> {
        self.table().1
    }
}

#[cfg(test)]
mod tests {
    use desktop_keys::Keys;
    use settings_file::desktop::Whose;

    use super::super::Settings;
    use super::*;

    fn laid(system: &str, personal: &str) -> (Table, Vec<String>) {
        let mut settings = Settings::default();
        let mut wrong = settings.lay("system", system, Whose::System);
        wrong.extend(settings.lay("personal", personal, Whose::Person));
        (settings.desktop_keys.table().0, wrong)
    }

    #[test]
    fn a_person_s_changes_are_laid_over_the_system_s_row_by_row() {
        let system = r#"{"keys": {"changed": {"clear": "Super+E", "lock": ""}}}"#;
        let (table, wrong) = laid(system, r#"{"keys": {"changed": {"lock": "Super+D"}}}"#);
        assert_eq!(wrong, [""; 0]);
        assert_eq!(table.shown("clear").as_deref(), Some("Super+E"));
        assert_eq!(table.shown("lock").as_deref(), Some("Super+D"));
    }

    #[test]
    fn a_change_that_cannot_be_is_said_and_the_row_is_as_the_file_before_has_it() {
        let system = r#"{"keys": {"changed": {"clear": "Super+E"}}}"#;
        let personal = r#"{"keys": {"changed": {"clear": "E", "spin": "Super+Q", "console": "",
            "card": 3, "super_menu": "Super+M"}}}"#;
        let (table, wrong) = laid(system, personal);
        assert_eq!(table.shown("clear").as_deref(), Some("Super+E"));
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
    fn keys_that_two_are_to_have_are_the_first_one_s_and_are_said_of_the_file_that_gave_them() {
        let system = r#"{"keys": {"changed": {"lock": "Super+D"}}}"#;
        let personal = r#"{"keys": {"own": [{"keys": "Super+D", "launcher": "terminal"},
            {"keys": "Super+F9", "launcher": "help"}]}}"#;
        let (table, wrong) = laid(system, personal);
        assert_eq!(
            wrong,
            [
                "system: `keys.changed.lock` is \"Super+D\", which `clear` has",
                "personal: `keys.own` has \"Super+D\", which `clear` has",
            ]
        );
        assert_eq!(table.shown("lock"), None);
        let own = table.holder(Keys::read("Super+F9").unwrap()).unwrap();
        assert_eq!((own.row, own.number), (None, 2));
    }
}
