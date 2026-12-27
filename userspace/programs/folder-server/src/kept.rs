// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a listing said of the files in a folder, kept for a moment.
//!
//! A program that lists a folder looks at each name in it right after. A
//! server that gives the names with what they are has answered those looks
//! already, and a folder of a thousand files costs one question, not a
//! thousand and one.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::hash::Hash;
use std::time::{Duration, Instant};

/// How many folders are kept, the newest, and how many files in all of them.
/// The files of a larger folder are asked for one by one.
const FOLDERS_MAX: usize = 16;
const FILES_MAX: usize = 1 << 18;

/// How long a folder is kept at the most, by who looks at its files one
/// after the other all the while.
const LONGEST: Duration = Duration::from_secs(10);

struct Folder<V> {
    since: Instant,
    used: Instant,
    files: HashMap<OsString, V>,
}

/// What is kept of the files `V` in each folder `K`.
pub struct Kept<K, V> {
    keeps: Duration,
    folders: HashMap<K, Folder<V>>,
}

impl<K: Eq + Hash + Clone, V> Kept<K, V> {
    /// Nothing yet. Each folder is kept until nobody looked at a file in it
    /// for `keeps`.
    #[must_use]
    pub fn new(keeps: Duration) -> Kept<K, V> {
        Kept { keeps, folders: HashMap::new() }
    }

    fn is_good(&self, folder: &Folder<V>) -> bool {
        folder.used.elapsed() < self.keeps && folder.since.elapsed() < LONGEST
    }

    /// Keeps what `folder` was found to hold just now.
    pub fn put(&mut self, folder: K, files: HashMap<OsString, V>) {
        let mut folders = std::mem::take(&mut self.folders);
        folders.retain(|_, folder| self.is_good(folder));
        folders.remove(&folder);
        if files.len() > FILES_MAX {
            self.folders = folders;
            return;
        }
        let count = |folders: &HashMap<K, Folder<V>>| -> usize {
            folders.values().map(|folder| folder.files.len()).sum()
        };
        while folders.len() >= FOLDERS_MAX || count(&folders) + files.len() > FILES_MAX {
            let oldest = folders.iter().min_by_key(|(_, folder)| folder.since);
            let Some(oldest) = oldest.map(|(folder, _)| folder.clone()) else { break };
            folders.remove(&oldest);
        }
        let now = Instant::now();
        folders.insert(folder, Folder { since: now, used: now, files });
        self.folders = folders;
    }

    /// What `name` in `folder` is, if that is kept. A name that a kept
    /// folder does not have may be there all the same: another program made
    /// it since, or the server takes the letters of a name as equal.
    pub fn find(&mut self, folder: &K, name: &OsStr) -> Option<&V> {
        if !self.is_good(self.folders.get(folder)?) {
            self.folders.remove(folder);
            return None;
        }
        let kept = self.folders.get_mut(folder)?;
        let found = kept.files.get(name)?;
        kept.used = Instant::now();
        Some(found)
    }

    /// Lets go of what is kept of `name` in the folders that `is_in` picks,
    /// and gives it: `name` was made there, changed or removed. The other
    /// names stay, so that a folder which is emptied one file after the
    /// other is listed once. If a folder does not have `name`, the server
    /// may take it for a name in other letters, and all of the folder goes.
    pub fn changed(&mut self, is_in: impl Fn(&K) -> bool, name: &OsStr) -> Option<V> {
        let mut was = None;
        self.folders.retain(|folder, kept| {
            if !is_in(folder) {
                return true;
            }
            let found = kept.files.remove(name);
            let has_it = found.is_some();
            was = found.or(was.take());
            has_it
        });
        was
    }

    /// Lets go of all.
    pub fn clear(&mut self) {
        self.folders.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_kept_until_it_changes_or_its_time_is_over() {
        let files = || HashMap::from([(OsString::from("a"), 1)]);
        let mut kept = Kept::new(Duration::from_secs(60));
        kept.put("music", files());
        assert_eq!(kept.find(&"music", OsStr::new("a")), Some(&1));
        assert_eq!(kept.find(&"music", OsStr::new("b")), None);
        kept.clear();
        assert_eq!(kept.find(&"music", OsStr::new("a")), None);
        let mut kept = Kept::new(Duration::ZERO);
        kept.put("music", files());
        assert_eq!(kept.find(&"music", OsStr::new("a")), None);
    }

    #[test]
    fn a_change_of_one_name_leaves_the_others() {
        let mut kept = Kept::new(Duration::from_secs(60));
        let files = |names: [&str; 2]| names.into_iter().map(|name| (name.into(), 1)).collect();
        kept.put("music", files(["a", "b"]));
        kept.put("photos", files(["a", "b"]));
        assert_eq!(kept.changed(|folder| *folder == "music", OsStr::new("a")), Some(1));
        assert_eq!(kept.find(&"music", OsStr::new("a")), None);
        assert_eq!(kept.find(&"music", OsStr::new("b")), Some(&1));
        assert_eq!(kept.find(&"photos", OsStr::new("a")), Some(&1));
        assert_eq!(kept.changed(|folder| *folder == "music", OsStr::new("B")), None);
        assert_eq!(kept.find(&"music", OsStr::new("b")), None, "`B` may be `b` there");
    }

    #[test]
    fn no_more_folders_are_kept_than_there_is_room_for() {
        let mut kept = Kept::new(Duration::from_secs(60));
        for folder in 0..=FOLDERS_MAX {
            kept.put(folder, HashMap::from([(OsString::from("a"), folder)]));
        }
        assert_eq!(kept.folders.len(), FOLDERS_MAX);
        assert_eq!(kept.find(&0, OsStr::new("a")), None, "the oldest went");
        let files = |count: usize| (0..count).map(|name| (name.to_string().into(), 0)).collect();
        let first = OsStr::new("0");
        kept.put(100, files(FILES_MAX / 2));
        kept.put(101, files(FILES_MAX / 2));
        assert_eq!(kept.folders.len(), 2, "large ones are counted by their files");
        kept.put(102, files(1));
        assert!(kept.find(&100, first).is_none() && kept.find(&101, first).is_some());
        kept.put(101, files(FILES_MAX + 1));
        assert!(kept.find(&101, first).is_none() && kept.find(&102, first).is_some());
    }
}
