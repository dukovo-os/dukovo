// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The watches of the folders in the index: up to 32,000, in four files of
//! inotify(7), each of which holds 8,192 (ADR 0615).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;

use sysapi::watch::{Changed, Watch, Watched};

use crate::store::Id;

/// How many files of watches there are at the most.
const FILES: usize = 4;

/// How many folders one of them watches: a little under the kernel's
/// limit.
const EACH: usize = 8_000;

/// Folders that are watched.
#[derive(Debug)]
pub struct Watches {
    files: Vec<File>,
    of: HashMap<Id, (usize, Watched)>,
    files_most: usize,
    each: usize,
}

#[derive(Debug)]
struct File {
    watch: Watch,
    folders: HashMap<Watched, Id>,
}

/// What watching a folder came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Watching {
    /// It is watched.
    Yes,
    /// There are too many already.
    NoRoom,
    /// It cannot be, or is not there.
    Not,
}

/// What changed in the folders since they were last asked.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// The names that changed, by folder.
    pub names: BTreeMap<Id, BTreeSet<String>>,
    /// Whether some changes were not told, so that anything may have
    /// changed.
    pub lost: bool,
}

impl Default for Watches {
    fn default() -> Watches {
        Watches::with(FILES, EACH)
    }
}

impl Watches {
    /// None yet, and no more than `files` files with `each` folders.
    #[must_use]
    pub fn with(files: usize, each: usize) -> Watches {
        Watches { files: Vec::new(), of: HashMap::new(), files_most: files, each }
    }

    /// Whether the folder `id` is watched.
    #[must_use]
    pub fn has(&self, id: Id) -> bool {
        self.of.contains_key(&id)
    }

    /// Watches the folder `id`, which is at `path`.
    pub fn add(&mut self, id: Id, path: &Path) -> Watching {
        if self.has(id) {
            return Watching::Yes;
        }
        let with_room = self.files.iter().position(|file| file.folders.len() < self.each);
        let at = match with_room {
            Some(at) => at,
            None if self.files.len() < self.files_most => match Watch::new() {
                Ok(watch) => {
                    self.files.push(File { watch, folders: HashMap::new() });
                    self.files.len() - 1
                }
                Err(_) => return Watching::NoRoom,
            },
            None => return Watching::NoRoom,
        };
        let file = &mut self.files[at];
        match file.watch.folder_and_written_files(path) {
            Ok(watched) => {
                // The folder that had this watch is the same one: it was
                // moved to where another was looked for.
                if let Some(before) = file.folders.insert(watched, id) {
                    self.of.remove(&before);
                }
                self.of.insert(id, (at, watched));
                Watching::Yes
            }
            // No space, as the kernel says for watches, too.
            Err(error) if error.kind() == io::ErrorKind::StorageFull => Watching::NoRoom,
            Err(_) => Watching::Not,
        }
    }

    /// Watches the folder `id` no more.
    pub fn remove(&mut self, id: Id) {
        if let Some((at, watched)) = self.of.remove(&id) {
            let file = &mut self.files[at];
            file.folders.remove(&watched);
            file.watch.stop(watched);
        }
    }

    /// What to wait on.
    pub fn waited_on(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        self.files.iter().map(|file| file.watch.as_fd())
    }

    /// What changed since this was last asked. Never waits.
    pub fn heard(&mut self) -> Heard {
        let mut heard = Heard::default();
        for file in &mut self.files {
            let Ok(changes) = file.watch.changes() else {
                heard.lost = true;
                continue;
            };
            for change in changes {
                match change {
                    Changed::Of(watched, Some(name)) => {
                        // A name that is no text is not in the index.
                        if let (Some(id), Ok(name)) =
                            (file.folders.get(&watched), name.into_string())
                        {
                            heard.names.entry(*id).or_default().insert(name);
                        }
                    }
                    // What becomes of the folder itself, the one it is in
                    // tells.
                    Changed::Of(_, None) | Changed::Written(_) => {}
                    Changed::Ended(watched) => {
                        if let Some(id) = file.folders.remove(&watched) {
                            self.of.remove(&id);
                        }
                    }
                    Changed::Any => heard.lost = true,
                }
            }
        }
        heard
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;

    use super::{Watches, Watching};

    #[test]
    fn folders_tell_of_their_names_until_there_is_no_more_room() {
        let top = std::env::temp_dir().join(format!("findd-watches-{}", std::process::id()));
        let folder = |name: &str| top.join(name);
        for name in ["a", "b", "c", "d"] {
            fs::create_dir_all(folder(name)).unwrap();
        }
        let mut watches = Watches::with(2, 1);
        assert_eq!(watches.add(1, &folder("a")), Watching::Yes);
        assert_eq!(watches.add(1, &folder("a")), Watching::Yes);
        assert_eq!(watches.add(2, &folder("b")), Watching::Yes);
        assert_eq!(watches.add(3, &folder("c")), Watching::NoRoom);
        fs::write(folder("b/tax"), "x").unwrap();
        fs::write(folder("c/tax"), "x").unwrap();
        let heard = watches.heard();
        assert_eq!(heard.names, BTreeMap::from([(2, BTreeSet::from(["tax".to_owned()]))]));
        assert!(!heard.lost);

        // A folder that is gone leaves its room to another.
        fs::remove_dir(folder("a")).unwrap();
        watches.heard();
        assert!(!watches.has(1));
        assert_eq!(watches.add(4, &folder("no such")), Watching::Not);
        assert_eq!(watches.add(3, &folder("c")), Watching::Yes);
        watches.remove(3);
        fs::write(folder("c/more"), "x").unwrap();
        assert!(watches.heard().names.is_empty());
        fs::remove_dir_all(&top).unwrap();
    }
}
