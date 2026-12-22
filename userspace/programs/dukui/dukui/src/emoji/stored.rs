// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The file that keeps the person's recent picks and skin tone between the
//! app's runs: `emoji.toml` in `.dukui/` of the app's data folder, beside
//! the windows' files and written through the same store. A file that
//! cannot be read is an empty one, which the store's log line tells.

use serde::{Deserialize, Serialize};

use super::{RECENT_MOST, Remembered, Tone};
use crate::stored::encode::Tree;
use crate::stored::store::{OWN, Store};

/// The file's name.
const NAME: &str = "emoji";

/// The longest pick read back, in bytes: the longest emoji is a family of
/// four with skin tones.
const LONGEST_PICK: usize = 64;

/// What the file holds.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Kept {
    recent: Vec<String>,
    tone: Tone,
}

impl Remembered {
    /// Takes what the app's last run left in `store`, and writes later
    /// changes there.
    pub(crate) fn load(&mut self, store: &mut Store) {
        let disk = store.disk(&format!("{OWN}/{NAME}"));
        let tree = |kept: &Kept| Tree::of(kept).unwrap_or(Tree::List(Vec::new()));
        let kept = disk.load::<Kept>(tree).value.unwrap_or_default();
        self.tone = kept.tone;
        self.recent = Vec::new();
        // The oldest first, so the cap keeps the latest.
        for pick in kept.recent.iter().take(RECENT_MOST).rev() {
            if !pick.is_empty() && pick.len() <= LONGEST_PICK {
                self.picked(pick);
            }
        }
        self.file = Some(store.own(disk));
    }

    /// Has `store` write what is remembered, once the file was read.
    pub(crate) fn save(&self, store: &mut Store) {
        let Some(file) = self.file else { return };
        let kept = Kept { recent: self.recent.clone(), tone: self.tone };
        store.put(file, Box::new(move || Tree::of(&kept)));
    }
}
