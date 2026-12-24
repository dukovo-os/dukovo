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

/// How many folders are kept, the newest.
const FOLDERS_MAX: usize = 16;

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
        while folders.len() >= FOLDERS_MAX {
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

    /// Lets go of what is kept of `folder`, in which something changed.
    pub fn changed(&mut self, folder: &K) {
        self.folders.remove(folder);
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
        kept.changed(&"music");
        assert_eq!(kept.find(&"music", OsStr::new("a")), None);
        let mut kept = Kept::new(Duration::ZERO);
        kept.put("music", files());
        assert_eq!(kept.find(&"music", OsStr::new("a")), None);
    }

    #[test]
    fn no_more_folders_are_kept_than_there_is_room_for() {
        let mut kept = Kept::new(Duration::from_secs(60));
        for folder in 0..=FOLDERS_MAX {
            kept.put(folder, HashMap::from([(OsString::from("a"), folder)]));
        }
        assert_eq!(kept.folders.len(), FOLDERS_MAX);
        assert_eq!(kept.find(&0, OsStr::new("a")), None, "the oldest went");
    }
}
