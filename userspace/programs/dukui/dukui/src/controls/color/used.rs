// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors the person used last in the app, which every chooser of it
//! offers: `colors.toml` in `.dukui/` of the app's data folder, beside the
//! emoji picker's file and written through the same store. A file that
//! cannot be read is an empty one, which the store's log line tells.

use std::cell::{Cell, RefCell};

use dukui_render::color::Color;
use serde::{Deserialize, Serialize};

use crate::stored::encode::Tree;
use crate::stored::store::{FileId, OWN, Store};

/// The file's name.
const NAME: &str = "colors";

/// How many colors are kept.
pub(super) const MOST: usize = 8;

/// What the file holds: the codes of the colors, the latest first.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    used: Vec<String>,
}

/// The colors used last, which the app's windows share.
#[derive(Debug, Default)]
pub(crate) struct UsedColors {
    colors: RefCell<Vec<Color>>,
    /// The file that keeps them, once the app read it.
    file: Cell<Option<FileId>>,
}

impl UsedColors {
    /// The colors, the latest first.
    pub(super) fn all(&self) -> Vec<Color> {
        self.colors.borrow().clone()
    }

    /// Keeps `color` as the latest; the oldest is forgotten past [`MOST`].
    fn add(&self, color: Color) {
        let mut colors = self.colors.borrow_mut();
        colors.retain(|kept| *kept != color);
        colors.insert(0, color);
        colors.truncate(MOST);
    }

    /// Takes what the app's last run left in `store`, and writes later
    /// changes there.
    pub(crate) fn load(&self, store: &mut Store) {
        let disk = store.disk(&format!("{OWN}/{NAME}"));
        let tree = |kept: &Kept| Tree::of(kept).unwrap_or(Tree::List(Vec::new()));
        let kept = disk.load::<Kept>(tree).value.unwrap_or_default();
        self.colors.borrow_mut().clear();
        // The oldest first, so the cap keeps the latest.
        for code in kept.used.iter().take(MOST).rev() {
            if let Ok(color) = Color::parse(code) {
                self.add(color);
            }
        }
        self.file.set(Some(store.own(disk)));
    }

    /// Keeps `color` as the latest, in `store` too once the file was read.
    pub(crate) fn remember(&self, color: Color, store: &mut Store) {
        self.add(color);
        let Some(file) = self.file.get() else { return };
        let used = self.colors.borrow().iter().map(Color::to_string).collect();
        let kept = Kept { used };
        store.put(file, Box::new(move || Tree::of(&kept)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_eight_colors_are_kept_and_one_used_again_comes_first() {
        let used = UsedColors::default();
        let gray = |level: u8| Color::rgb8(level, level, level);
        (0..10).for_each(|level| used.add(gray(level)));
        used.add(gray(5));
        let expected = [5, 9, 8, 7, 6, 4, 3, 2].map(gray);
        assert_eq!(used.all(), expected);
    }
}
