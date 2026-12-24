// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders that were opened last, the newest first: where a new window
//! opens if the person wants the last folder, and what Atlas's button on
//! the taskbar lists. With them is what the person looked for last, if
//! `search.remember` of files.json(5) says so.
//!
//! They are the state of the windows and no setting, so they are kept in
//! [`FILE`] of the home folder. Atlas writes it at each folder it opens, and
//! the desktop reads it when it shows the list. A file that cannot be read
//! is as if it were not there; the next folder writes a new one.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use settings_file::change;
use settings_file::files::{Files, OpenAt};

use crate::places::{Places, Where};

/// The file, in the home folder.
pub const FILE: &str = ".local/state/files/folders.json";

/// How many it holds: more than any list shows, since some of them may be
/// on a drive that is not there.
pub const MOST: usize = 20;

/// What the file holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    /// The paths, the newest first.
    folders: Vec<String>,
    /// What was typed to look for files, the newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    searches: Vec<String>,
}

/// Something that is new to the file.
#[derive(Clone, Debug, PartialEq, Eq)]
enum New {
    /// A window opened the folder with this path.
    Folder(String),
    /// The person looked for this.
    Search(String),
    /// What they looked for is no longer to be kept.
    NoSearches,
}

impl Kept {
    fn of(text: &str) -> Kept {
        let mut kept: Kept = serde_json::from_str(text).unwrap_or_default();
        kept.folders.retain(|path| path.starts_with('/'));
        kept.folders.truncate(MOST);
        kept.searches.truncate(MOST);
        kept
    }

    /// Puts what is `new` in front.
    fn hear(&mut self, new: &New) {
        let (list, first) = match new {
            New::Folder(path) => (&mut self.folders, path),
            New::Search(typed) => (&mut self.searches, typed),
            New::NoSearches => return self.searches.clear(),
        };
        list.retain(|its| its != first);
        list.insert(0, first.clone());
        list.truncate(MOST);
    }
}

/// The folders that were opened last.
#[derive(Clone, Debug)]
pub struct Lately {
    file: PathBuf,
    kept: Kept,
}

/// What is still to be written down.
#[must_use = "it is not remembered when the program ends"]
#[derive(Debug)]
pub struct Write {
    file: PathBuf,
    new: New,
}

impl Write {
    /// Writes it before what other windows wrote. It waits for the disk.
    ///
    /// # Errors
    ///
    /// Why the file was not written, in words for the log.
    pub fn write(self) -> Result<(), String> {
        change(&self.file, |before| {
            let mut kept = before.map_or_default(Kept::of);
            kept.hear(&self.new);
            serde_json::to_string(&kept).map(Some).map_err(|error| error.to_string())
        })
        .map(|_| ())
    }
}

impl Lately {
    /// The folders of the person whose home `places` knows.
    #[must_use]
    pub fn read(places: &Places) -> Lately {
        Lately::of(Path::new(places.home()).join(FILE))
    }

    /// The folders that the file `file` holds.
    #[must_use]
    pub fn of(file: PathBuf) -> Lately {
        let text = settings_file::read(&file).ok().flatten();
        Lately { file, kept: text.as_deref().map_or_default(Kept::of) }
    }

    /// Their paths, the newest first. Some may be gone by now.
    pub fn folders(&self) -> impl Iterator<Item = &str> {
        self.kept.folders.iter().map(String::as_str)
    }

    /// Notes that a window opened `at`, and gives what writes it down. There
    /// is nothing to write for the folder that is the newest already, and
    /// for a place that is no folder of the person's.
    pub fn opened(&mut self, at: &Where) -> Option<Write> {
        let Where::Folder(path) = at else { return None };
        if self.kept.folders.first() == Some(path) {
            return None;
        }
        Some(self.hear(New::Folder(path.clone())))
    }

    /// What the person looked for, as they typed it, the newest first.
    pub fn searches(&self) -> impl Iterator<Item = &str> {
        self.kept.searches.iter().map(String::as_str)
    }

    /// Notes that the person looked for `typed`, and gives what writes it
    /// down, unless it is the newest already or nothing.
    pub fn looked_for(&mut self, typed: &str) -> Option<Write> {
        let typed = typed.trim();
        if typed.is_empty() || self.searches().next() == Some(typed) {
            return None;
        }
        Some(self.hear(New::Search(typed.to_owned())))
    }

    /// Forgets what the person looked for, and gives what takes it out of
    /// the file, if there is anything.
    pub fn forget_searches(&mut self) -> Option<Write> {
        (!self.kept.searches.is_empty()).then(|| self.hear(New::NoSearches))
    }

    fn hear(&mut self, new: New) -> Write {
        self.kept.hear(&new);
        Write { file: self.file.clone(), new }
    }

    /// Where a new window opens that nobody gave a folder, by `open_at` of
    /// files.json(5).
    #[must_use]
    pub fn first_place(&self, files: &Files, places: &Places) -> Where {
        let folder = match &files.open_at {
            OpenAt::Computer => return Where::Computer,
            OpenAt::Folder(path) => Some(path.as_str()),
            OpenAt::Last => self.folders().next(),
            OpenAt::Home => None,
        };
        Where::Folder(folder.unwrap_or(places.home()).to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn at(path: &str) -> Where {
        Where::Folder(path.to_owned())
    }

    fn folders(lately: &Lately) -> Vec<&str> {
        lately.folders().collect()
    }

    #[test]
    fn what_two_windows_open_is_kept_together() {
        let scratch = Scratch::new();
        let file = PathBuf::from(scratch.path("state/folders.json"));
        let (mut one, mut two) = (Lately::of(file.clone()), Lately::of(file.clone()));
        one.opened(&at("/a")).unwrap().write().unwrap();
        two.opened(&at("/b")).unwrap().write().unwrap();
        one.opened(&at("/c")).unwrap().write().unwrap();
        assert_eq!(folders(&one), ["/c", "/a"]);
        assert_eq!(folders(&Lately::of(file.clone())), ["/c", "/b", "/a"]);
        assert!(one.opened(&at("/c")).is_none(), "it is the newest already");
        one.opened(&at("/a")).unwrap().write().unwrap();
        assert_eq!(folders(&Lately::of(file)), ["/a", "/c", "/b"], "each is there once");
    }

    #[test]
    fn only_folders_of_the_person_are_kept_and_no_more_than_fit() {
        let scratch = Scratch::new();
        let mut lately = Lately::of(scratch.path("folders.json").into());
        assert!(lately.opened(&Where::Trash).is_none());
        assert!(lately.opened(&Where::Computer).is_none());
        assert!(lately.opened(&Where::Administrator("/system".into())).is_none());
        for number in 0..=MOST {
            lately.opened(&at(&format!("/{number}"))).unwrap().write().unwrap();
        }
        assert_eq!(folders(&lately).len(), MOST);
        assert_eq!(folders(&Lately::of(scratch.path("folders.json").into())), folders(&lately));
        scratch.write("folders.json", r#"{"folders": ["a", "/b"]}"#);
        assert_eq!(folders(&Lately::of(scratch.path("folders.json").into())), ["/b"]);
        scratch.write("folders.json", "[");
        assert!(folders(&Lately::of(scratch.path("folders.json").into())).is_empty());
    }

    #[test]
    fn what_was_looked_for_is_kept_until_it_is_forgotten() {
        let scratch = Scratch::new();
        let file = PathBuf::from(scratch.path("folders.json"));
        let mut lately = Lately::of(file.clone());
        lately.opened(&at("/a")).unwrap().write().unwrap();
        lately.looked_for("tax ").unwrap().write().unwrap();
        lately.looked_for("kind:picture").unwrap().write().unwrap();
        assert!(lately.looked_for(" kind:picture").is_none(), "it is the newest already");
        assert!(lately.looked_for(" ").is_none());
        let mut other = Lately::of(file.clone());
        assert_eq!(other.searches().collect::<Vec<_>>(), ["kind:picture", "tax"]);
        other.forget_searches().unwrap().write().unwrap();
        assert!(other.forget_searches().is_none());
        let after = Lately::of(file);
        assert_eq!((after.searches().count(), folders(&after)), (0, vec!["/a"]));
    }

    #[test]
    fn a_new_window_opens_where_the_settings_say() {
        let scratch = Scratch::new();
        let places = Places::new("/users/dana");
        let mut lately = Lately::of(scratch.path("folders.json").into());
        let first = |lately: &Lately, open_at| {
            lately.first_place(&Files { open_at, ..Files::default() }, &places)
        };
        assert_eq!(first(&lately, OpenAt::Home), at("/users/dana"));
        assert_eq!(first(&lately, OpenAt::Last), at("/users/dana"), "nothing was open yet");
        let _ = lately.opened(&at("/shared"));
        assert_eq!(first(&lately, OpenAt::Last), at("/shared"));
        assert_eq!(first(&lately, OpenAt::Computer), Where::Computer);
        assert_eq!(first(&lately, OpenAt::Folder("/x".into())), at("/x"));
    }
}
