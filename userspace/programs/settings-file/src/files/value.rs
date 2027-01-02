// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A setting of files as its file has it, by its key: for a program that
//! writes a key, or that shows any of them, as Settings does.

use serde_json::{Value, json};

use super::{Favorite, Files, KEYS, Kept, Look, NewIn, OpenAt, Plugged, When};
use crate::laid::word;

impl OpenAt {
    /// The word for it in `open_at`, or the folder's path.
    #[must_use]
    pub fn word(&self) -> &str {
        match self {
            OpenAt::Home => "home",
            OpenAt::Computer => "computer",
            OpenAt::Last => "last",
            OpenAt::Folder(path) => path,
        }
    }
}

impl Files {
    /// The names of the keys, such as `trash.days`, but `fixed`.
    pub fn keys() -> impl Iterator<Item = &'static str> {
        KEYS.iter().map(|(name, _)| *name)
    }

    /// The setting `key` as the file would have it. Nothing for no key of
    /// the file's.
    #[must_use]
    pub fn value(&self, key: &str) -> Option<Value> {
        let (sidebar, search) = (&self.sidebar, &self.search);
        Some(match key {
            "open_at" => json!(self.open_at.word()),
            "new_in" => word(&NewIn::WORDS, &self.new_in),
            "tab_row" => json!(self.tab_row),
            "view.default" => word(&Look::WORDS, &self.view.default),
            "view.same" => json!(self.view.same),
            "folders_first" => json!(self.folders_first),
            "hidden" => json!(self.hidden),
            "endings" => json!(self.endings),
            "check_boxes" => word(&When::CHECK_BOXES, &self.check_boxes),
            "folder_sizes" => word(&When::FOLDER_SIZES, &self.folder_sizes),
            "pictures" => word(&When::PICTURES, &self.pictures),
            "branches" => word(&When::BRANCHES, &self.branches),
            "units" => json!(if self.in_1024s { 1_024 } else { 1_000 }),
            "ask_trash" => json!(self.ask_trash),
            "sidebar.join" => json!(sidebar.join),
            "sidebar.favorites" => sidebar.favorites.iter().map(Favorite::entry).collect(),
            "sidebar.order" => json!(sidebar.order),
            "sidebar.hidden" => json!(sidebar.hidden),
            "trash.days" => self.trash.days.map_or(json!("never"), |days| json!(days)),
            "search.files" => json!(search.files),
            "search.inside" => json!(search.inside),
            "search.battery" => json!(search.battery),
            "search.add" => json!(search.add),
            "search.skip" => json!(search.skip),
            "search.built" => json!(search.built),
            "search.remember" => json!(search.remember),
            "search.kept" => search.kept.iter().map(Kept::entry).collect(),
            "drives.stick" => word(&Plugged::DRIVE, &self.drives.stick),
            "drives.phone" => word(&Plugged::PHONE, &self.drives.phone),
            "drives.disc" => word(&Plugged::DRIVE, &self.drives.disc),
            "drives.everyone" => json!(self.drives.everyone),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::laid::Whose;

    /// A file that has every key, each other than as built.
    const EVERY: &str = r#"{
        "open_at": "/home/dana/work", "new_in": "window", "tab_row": true,
        "view": {"default": "tiles", "same": true},
        "folders_first": false, "hidden": true, "endings": false,
        "check_boxes": "always", "folder_sizes": "never", "pictures": "never",
        "branches": "always",
        "units": 1024, "ask_trash": true,
        "sidebar": {"join": false, "order": ["/home/dana/music"], "hidden": ["/home/dana/videos"],
            "favorites": ["/volumes/a", {"path": "/shared/b", "name": "Ours"}]},
        "trash": {"days": "never"},
        "search": {"files": false, "inside": false, "battery": false, "add": ["/shared/b"],
            "skip": ["/home/dana/old"], "built": true, "remember": true,
            "kept": [{"name": "Tax", "looks_for": "tax", "in": "/shared/b", "hidden": true}]},
        "drives": {"stick": "nothing", "phone": "photos", "disc": "open",
            "everyone": ["1A2B-3C4D"]}
    }"#;

    #[test]
    fn what_a_key_is_said_to_be_reads_as_the_same_setting() {
        let mut every = Files::default();
        // The system's file, as the drives that are everyone's count there.
        assert_eq!(every.lay("every", EVERY, Whose::System), [""; 0]);
        for key in Files::keys() {
            let value = every.value(key).unwrap_or_else(|| panic!("{key} has no value"));
            assert_ne!(Files::default().value(key), Some(value.clone()), "{key}");
        }
        for from in [Files::default(), every.clone()] {
            let mut read = every.clone();
            for key in Files::keys() {
                let value = from.value(key);
                let file = match key.split_once('.') {
                    Some((group, within)) => json!({ group: { within: value } }),
                    None => json!({ key: value }),
                };
                assert_eq!(read.lay("said", &file.to_string(), Whose::System), [""; 0], "{key}");
            }
            assert_eq!(read, from);
        }
        assert_eq!(Files::default().value("trash.size"), None);
    }
}
