// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the icons stand that desktop.json(5) does not list: the files of
//! the Desktop folder, the drives, the Trash and their like.
//!
//! The places are in `~/.local/state/desktopd/icons.json`, the person's
//! alone. A file's goes by its name, and its number on the disk is kept with
//! it, so that one that gets another name, whoever gives it, stays where it
//! is ([`Kept::follow`]). The place of a file that is gone is kept too, for
//! when it comes back out of the Trash.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use file_kit::names::Name;
use serde::{Deserialize, Serialize};
use settings_file::desktop::At;

use super::Id;
use crate::store::{self, Save, Saves};

/// The file's place below the home folder.
pub const PERSONAL: &str = ".local/state/desktopd/icons.json";

/// How many places are kept at the most, which are more than a screen has
/// cells: the oldest goes first.
const MOST: usize = 2_000;

/// The most bytes of the file, which every place with the longest name fits
/// in.
const FILE_MOST: u64 = 4 * 1024 * 1024;

/// The number of a file: its filesystem's, and its own there.
pub type Number = (u64, u64);

/// An icon as it stands on a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    /// What it is.
    pub id: Id,
    /// The number of a file.
    pub number: Option<Number>,
    /// Where it stands, for one that is to stay there.
    pub at: Option<At>,
}

/// The place of an icon.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    at: At,
    /// The number of a file, once it was seen.
    number: Option<Number>,
    /// When it was set last: a higher one was later.
    turn: u64,
}

/// The same as the file has it.
#[derive(Debug, Serialize, Deserialize)]
struct Written {
    icon: String,
    at: (f64, f64),
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<Number>,
}

/// The places of the icons.
#[derive(Debug)]
pub struct Kept {
    icons: HashMap<Id, Place>,
    /// The last [`Place::turn`].
    turn: u64,
    saves: Saves,
}

impl Kept {
    /// Those in `file`. The words say why a file that is there was not taken.
    #[must_use]
    pub fn load(file: PathBuf) -> (Kept, Option<String>) {
        let (icons, wrong) = store::load(&file, FILE_MOST, parse);
        let icons: HashMap<Id, Place> = icons;
        (Kept { turn: icons.len() as u64, icons, saves: Saves::to(file) }, wrong)
    }

    /// Where the icon of `id` stands, if it has a place.
    #[must_use]
    pub fn at(&self, id: &Id) -> Option<At> {
        self.icons.get(id).map(|icon| icon.at)
    }

    /// The names of the files that have a place.
    pub fn files(&self) -> impl Iterator<Item = &Name> {
        self.icons.keys().filter_map(Id::file)
    }

    fn next_turn(&mut self) -> u64 {
        self.turn += 1;
        self.turn
    }

    /// Has the icons stand at `places`. Whether that changed anything.
    pub fn stand(&mut self, places: &[(Id, At)]) -> bool {
        let mut changed = false;
        // An app's is in desktop.json(5), and "More" is where there is room.
        let its = places.iter().filter(|(id, _)| !matches!(id, Id::App(_) | Id::More));
        for (id, at) in its {
            let turn = self.next_turn();
            let before = self.icons.get(id).copied();
            changed |= before.is_none_or(|before| before.at != *at);
            let number = before.and_then(|before| before.number);
            self.icons.insert(id.clone(), Place { at: *at, number, turn });
        }
        self.forget_oldest();
        changed
    }

    fn forget_oldest(&mut self) {
        let over = self.icons.len().saturating_sub(MOST);
        if over > 0 {
            let mut turns: Vec<u64> = self.icons.values().map(|icon| icon.turn).collect();
            turns.sort_unstable();
            let first = turns[over];
            self.icons.retain(|_, icon| icon.turn >= first);
        }
    }

    /// Has none stand anywhere of its own.
    pub fn forget(&mut self) -> bool {
        !std::mem::take(&mut self.icons).is_empty()
    }

    /// The file `from` is called `to` now and stays where it is.
    pub fn rename(&mut self, from: &Name, to: &Name) -> bool {
        let Some(its) = self.icons.remove(&Id::File(Arc::clone(from))) else { return false };
        self.icons.insert(Id::File(Arc::clone(to)), its);
        true
    }

    /// Whether [`Kept::follow`] would learn something of `seen`.
    #[must_use]
    pub fn is_news(&self, seen: &Seen) -> bool {
        match self.icons.get(&seen.id) {
            Some(icon) => seen.number.is_some() && icon.number != seen.number,
            None => seen.at.is_some(),
        }
    }

    /// Takes in the icons `seen`, which are there. A file that has a new name
    /// takes the place of the name it had, unless `is_there` says that this
    /// is a file too. Any other without a place gets the one where it stands.
    /// Whether that changed anything.
    pub fn follow(&mut self, seen: &[Seen], is_there: impl Fn(&Name) -> bool) -> bool {
        let mut changed = false;
        let numbered = self.icons.iter().filter_map(|(id, icon)| Some((icon.number?, id.file()?)));
        let old: HashMap<Number, Name> =
            numbered.map(|(number, name)| (number, Arc::clone(name))).collect();
        for Seen { id, number, at } in seen {
            if let Some(icon) = self.icons.get_mut(id) {
                if let Some(number) = number {
                    changed |= icon.number.replace(*number) != Some(*number);
                }
                continue;
            }
            let before = number.and_then(|number| old.get(&number));
            let before = before.filter(|before| !is_there(before));
            if let (Some(before), Id::File(name)) = (before, id)
                && self.rename(before, name)
            {
                changed = true;
            } else if let Some(at) = at {
                let turn = self.next_turn();
                self.icons.insert(id.clone(), Place { at: *at, number: *number, turn });
                changed = true;
            }
        }
        self.forget_oldest();
        changed
    }

    /// The write of the places as they are now, the one that was set last at
    /// the end.
    ///
    /// # Errors
    ///
    /// Why there is none.
    pub fn save(&mut self) -> io::Result<Save> {
        let mut icons: Vec<(&Id, &Place)> = self.icons.iter().collect();
        icons.sort_unstable_by_key(|(_, icon)| icon.turn);
        let written = icons.into_iter().map(|(id, icon)| Written {
            icon: id.word(),
            at: (icon.at.column(), icon.at.row()),
            file: icon.number,
        });
        let bytes = serde_json::to_vec(&written.collect::<Vec<_>>())?;
        Ok(self.saves.of(bytes))
    }
}

/// The places in `bytes`, without what cannot be one.
fn parse(bytes: &[u8]) -> Result<HashMap<Id, Place>, String> {
    let written: Vec<Written> = serde_json::from_slice(bytes).map_err(|why| why.to_string())?;
    let is_place = |at: f64| at.is_finite() && at >= 0.0;
    let icons = (0..).zip(written).filter_map(|(turn, written)| {
        let Written { icon, at: (column, row), file } = written;
        let id = Id::of_word(&icon).filter(|_| is_place(column) && is_place(row))?;
        Some((id, Place { at: At::new(column, row), number: file, turn }))
    });
    Ok(icons.take(MOST).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(name: &str) -> (Kept, PathBuf) {
        let file = crate::scratch::folder(name).join("desktopd/icons.json");
        (Kept::load(file.clone()).0, file)
    }

    fn file(name: &str) -> Id {
        Id::File(name.into())
    }

    fn at(column: f64, row: f64) -> At {
        At::new(column, row)
    }

    #[test]
    fn places_are_kept_but_for_those_of_apps() {
        let (mut kept, path) = kept("places");
        let places = [
            (file("a.txt"), at(1.0, 2.5)),
            (Id::Trash, at(0.0, 0.0)),
            (Id::App("terminal".into()), at(3.0, 3.0)),
        ];
        assert!(kept.stand(&places));
        assert!(!kept.stand(&places), "nothing new");
        kept.save().unwrap().write().unwrap();
        let (again, wrong) = Kept::load(path);
        assert_eq!(wrong, None);
        assert_eq!(again.at(&file("a.txt")), Some(at(1.0, 2.5)));
        assert_eq!(again.at(&Id::Trash), Some(at(0.0, 0.0)));
        assert_eq!(again.at(&Id::App("terminal".into())), None);
    }

    fn seen(name: &str, number: Number, at: Option<At>) -> Seen {
        Seen { id: file(name), number: Some(number), at }
    }

    #[test]
    fn a_file_with_a_new_name_stays_where_it_is() {
        let (mut kept, _) = kept("renamed");
        kept.stand(&[(file("a.txt"), at(1.0, 1.0)), (file("b.txt"), at(2.0, 2.0))]);
        let there = |names: &'static [&str]| move |name: &Name| names.contains(&&**name);
        let files = [seen("a.txt", (1, 7), None), seen("b.txt", (1, 8), None)];
        assert!(files.iter().all(|seen| kept.is_news(seen)));
        assert!(kept.follow(&files, there(&["a.txt", "b.txt"])));
        assert!(!files.iter().any(|seen| kept.is_news(seen)));
        assert!(!kept.follow(&files, there(&["a.txt", "b.txt"])));
        // Where it stands for now is not its place.
        let named = [seen("c.txt", (1, 7), Some(at(0.0, 0.0)))];
        assert!(kept.follow(&named, there(&["b.txt", "c.txt"])));
        assert_eq!(kept.at(&file("c.txt")), Some(at(1.0, 1.0)));
        assert_eq!(kept.at(&file("a.txt")), None);
        // A second name of a file that is there has a place of its own.
        let second = [seen("d.txt", (1, 8), Some(at(3.0, 0.0)))];
        assert!(kept.follow(&second, there(&["b.txt", "c.txt", "d.txt"])));
        assert_eq!(kept.at(&file("d.txt")), Some(at(3.0, 0.0)));
        assert_eq!(kept.at(&file("b.txt")), Some(at(2.0, 2.0)));
    }

    #[test]
    fn a_name_given_here_takes_the_place_along() {
        let (mut kept, _) = kept("given");
        kept.stand(&[(file("a.txt"), at(1.0, 1.0)), (file("b.txt"), at(2.0, 2.0))]);
        assert!(kept.rename(&"a.txt".into(), &"b.txt".into()));
        assert_eq!(kept.at(&file("b.txt")), Some(at(1.0, 1.0)));
        assert_eq!(kept.icons.len(), 1);
        assert!(!kept.rename(&"a.txt".into(), &"c.txt".into()));
    }

    #[test]
    fn the_places_that_were_set_first_are_forgotten_first() {
        let (mut kept, _) = kept("many");
        kept.stand(&[(Id::Trash, at(0.0, 0.0))]);
        let many: Vec<_> = (0..MOST).map(|n| (file(&format!("{n}")), at(1.0, 1.0))).collect();
        kept.stand(&many);
        assert_eq!(kept.icons.len(), MOST);
        assert_eq!(kept.at(&Id::Trash), None);
        assert_eq!(kept.at(&file("0")), Some(at(1.0, 1.0)));
    }

    #[test]
    fn a_file_that_holds_no_places_is_set_aside() {
        let (_, path) = kept("broken");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "[{\"icon\": 3}]").unwrap();
        let (kept, wrong) = Kept::load(path.clone());
        assert!(wrong.unwrap().contains("icons.json.bad"));
        assert_eq!(kept.at(&Id::Trash), None);
        let odd = r#"[{"icon": "trash", "at": [-1, 0]}, {"icon": "what", "at": [0, 0]}]"#;
        std::fs::write(&path, odd).unwrap();
        let (kept, wrong) = Kept::load(path);
        assert_eq!((kept.icons.len(), wrong), (0, None));
    }
}
