// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a listing said of the files in a folder, kept for a moment.
//!
//! A program that lists a folder looks at each name in it right after. A
//! server that gives the names with what they are has answered those looks
//! already, and a folder of a thousand files costs one question, not a
//! thousand and one.
//!
//! The kernel looks at each folder on the way to a file, for every file that
//! a path names. What those looks found is kept as well, or a file would cost
//! as many questions as there are folders above it.
//!
//! What is kept is for showing. Who opens a file asks the server, and so does
//! every look at that name from there on ([`Kept::ask_again`]), or a file
//! that another computer saved since the listing would pass for the old one.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::hash::Hash;
use std::time::{Duration, Instant};

/// How many folders are kept, the newest, and how many files in all of them.
/// The files of a larger folder are asked for one by one.
const FOLDERS_MAX: usize = 16;
const FILES_MAX: usize = 1 << 18;

/// How many folders on the way to files are kept, the newest.
const WAYS_MAX: usize = 32;

/// How long a folder is kept at the most, by who looks at its files one
/// after the other all the while.
const LONGEST: Duration = Duration::from_secs(10);

struct Folder<V> {
    since: Instant,
    used: Instant,
    files: HashMap<OsString, V>,
    /// Which of the files the server is asked about all the same.
    asked: HashSet<OsString>,
}

/// What a look at `name` in `folder`, a folder itself, found.
struct Way<K, V> {
    folder: K,
    name: OsString,
    since: Instant,
    what: V,
}

/// What is kept of the files `V` in each folder `K`.
pub struct Kept<K, V> {
    keeps: Duration,
    folders: HashMap<K, Folder<V>>,
    ways: VecDeque<Way<K, V>>,
}

impl<K: Eq + Hash + Clone, V> Kept<K, V> {
    /// Nothing yet. Each folder is kept until nobody looked at a file in it
    /// for `keeps`.
    #[must_use]
    pub fn new(keeps: Duration) -> Kept<K, V> {
        Kept { keeps, folders: HashMap::new(), ways: VecDeque::new() }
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
        folders.insert(folder, Folder { since: now, used: now, files, asked: HashSet::new() });
        self.folders = folders;
    }

    /// What `name` in `folder` is, if that is kept and the server need not be
    /// [asked again](Kept::ask_again). A name that a kept folder does not
    /// have may be there all the same: another program made it since, or the
    /// server takes the letters of a name as equal.
    pub fn find(&mut self, folder: &K, name: &OsStr) -> Option<&V> {
        if !self.is_good(self.folders.get(folder)?) {
            self.folders.remove(folder);
            return None;
        }
        let kept = self.folders.get_mut(folder)?;
        if kept.asked.contains(name) {
            return None;
        }
        let found = kept.files.get(name)?;
        kept.used = Instant::now();
        Some(found)
    }

    /// Has the server be asked about `name` in the folders that `is_in`
    /// picks, until they are listed again: what a listing said of it is too
    /// old to go by. The name itself stays known.
    pub fn ask_again(&mut self, is_in: impl Fn(&K) -> bool, name: &OsStr) {
        for (folder, kept) in &mut self.folders {
            if is_in(folder) && kept.files.contains_key(name) {
                kept.asked.insert(name.to_owned());
            }
        }
    }

    /// Keeps what a look at `name` in `folder` found just now, if that is a
    /// folder itself. A look at a file is not kept: nothing lies behind it.
    pub fn put_way(&mut self, folder: K, name: &OsStr, what: V) {
        self.ways.retain(|way| way.since.elapsed() < self.keeps);
        self.ways.truncate(WAYS_MAX - 1);
        self.ways.push_front(Way { folder, name: name.to_owned(), since: Instant::now(), what });
    }

    /// What a look at `name` in `folder` found, if it was a folder and the
    /// look is not older than `keeps`, however often it is asked for.
    #[must_use]
    pub fn way(&self, folder: &K, name: &OsStr) -> Option<&V> {
        let way = self.ways.iter().find(|way| way.folder == *folder && way.name == name)?;
        (way.since.elapsed() < self.keeps).then_some(&way.what)
    }

    /// Lets go of what a look at `name` in `folder` found: something in that
    /// folder changed, and its times with it.
    pub fn drop_way(&mut self, folder: &K, name: &OsStr) {
        self.ways.retain(|way| way.folder != *folder || way.name != name);
    }

    /// Lets go of what is kept of `name` in the folders that `is_in` picks,
    /// and gives it: `name` was made there, changed or removed. The other
    /// names stay, so that a folder which is emptied one file after the
    /// other is listed once. If a folder does not have `name`, the server
    /// may take it for a name in other letters, and all of the folder goes.
    /// So do the looks at the folders in it.
    pub fn changed(&mut self, is_in: impl Fn(&K) -> bool, name: &OsStr) -> Option<V> {
        let (gone, stay) = self.ways.drain(..).partition(|way| is_in(&way.folder));
        self.ways = stay;
        let gone: VecDeque<Way<K, V>> = gone;
        let mut was = gone.into_iter().find(|way| way.name == name).map(|way| way.what);
        self.folders.retain(|folder, kept| {
            if !is_in(folder) {
                return true;
            }
            kept.asked.remove(name);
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
        self.ways.clear();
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
    fn a_name_that_is_asked_again_is_known_and_not_told() {
        let name = OsStr::new;
        let mut kept = Kept::new(Duration::from_secs(60));
        let files = || ["a", "b"].into_iter().map(|name| (name.into(), 1)).collect();
        kept.put("music", files());
        kept.ask_again(|folder| *folder == "music", name("a"));
        kept.ask_again(|folder| *folder == "music", name("c"));
        assert_eq!(kept.find(&"music", name("a")), None);
        assert_eq!(kept.find(&"music", name("b")), Some(&1));
        assert_eq!(kept.changed(|folder| *folder == "music", name("a")), Some(1));
        assert_eq!(kept.find(&"music", name("b")), Some(&1), "the others stay");
        kept.ask_again(|_| true, name("b"));
        kept.put("music", files());
        assert_eq!(kept.find(&"music", name("b")), Some(&1), "it was listed again");
    }

    #[test]
    fn a_folder_on_the_way_is_kept_until_something_in_the_one_above_changes() {
        let name = OsStr::new;
        let mut kept = Kept::new(Duration::from_secs(60));
        kept.put_way("top", name("music"), 1);
        kept.put_way("top", name("photos"), 2);
        kept.put_way("music", name("live"), 3);
        assert_eq!(kept.way(&"top", name("music")), Some(&1));
        assert_eq!(kept.way(&"top", name("live")), None);
        assert_eq!(kept.find(&"top", name("music")), None, "it was not listed");
        assert_eq!(kept.changed(|folder| *folder == "top", name("music")), Some(1));
        assert_eq!(kept.way(&"top", name("music")), None);
        assert_eq!(kept.way(&"top", name("photos")), None, "it may be `music` in other letters");
        assert_eq!(kept.way(&"music", name("live")), Some(&3));
        kept.put_way("music", name("studio"), 4);
        kept.drop_way(&"music", name("live"));
        assert_eq!(kept.way(&"music", name("live")), None);
        assert_eq!(kept.way(&"music", name("studio")), Some(&4));
        kept.clear();
        assert_eq!(kept.way(&"music", name("studio")), None);
        let mut kept = Kept::new(Duration::ZERO);
        kept.put_way("top", name("music"), 1);
        assert_eq!(kept.way(&"top", name("music")), None);
    }

    #[test]
    fn the_newest_folders_on_the_way_are_kept() {
        let mut kept = Kept::new(Duration::from_secs(60));
        for folder in 0..=WAYS_MAX {
            kept.put_way(folder, OsStr::new("a"), folder);
        }
        assert_eq!(kept.ways.len(), WAYS_MAX);
        assert_eq!(kept.way(&0, OsStr::new("a")), None);
        assert_eq!(kept.way(&1, OsStr::new("a")), Some(&1));
        assert_eq!(kept.way(&WAYS_MAX, OsStr::new("a")), Some(&WAYS_MAX));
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
