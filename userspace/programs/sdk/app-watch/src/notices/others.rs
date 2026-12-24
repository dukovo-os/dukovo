// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notices of macOS and Windows, which follow a folder with all that is
//! below it.

use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

/// The notices of some folders, until it is dropped.
#[derive(Debug)]
pub(crate) struct Notices {
    watcher: RecommendedWatcher,
    followed: BTreeSet<PathBuf>,
}

impl Notices {
    /// Notices of no folder yet, each of which calls `notice` on a thread of
    /// their own. What changes in the folders `not` gives none.
    pub(crate) fn new(not: &[PathBuf], notice: impl Fn() + Send + 'static) -> io::Result<Notices> {
        // macOS names a folder that is reached through a link by its real
        // path.
        let real = not.iter().filter_map(|folder| folder.canonicalize().ok());
        let not: Vec<PathBuf> = not.iter().cloned().chain(real).collect();
        let watcher = notify::recommended_watcher(move |heard: notify::Result<Event>| {
            // Notices that failed may have been of anything.
            let news = heard.map_or(true, |event| {
                let counts = |path: &PathBuf| !not.iter().any(|not| path.starts_with(not));
                !matches!(event.kind, EventKind::Access(_))
                    && (event.paths.is_empty() || event.paths.iter().any(counts))
            });
            if news {
                notice();
            }
        });
        Ok(Notices { watcher: watcher.map_err(io::Error::other)?, followed: BTreeSet::new() })
    }

    /// Follows `folders` and no others, and says whether there is one among
    /// them that was not followed until now, whose changes before this
    /// call gave no notice.
    ///
    /// # Errors
    ///
    /// When the system has no notices to give of one.
    pub(crate) fn follow(&mut self, folders: &BTreeSet<PathBuf>) -> io::Result<bool> {
        // Those that are below no other bring the others with them.
        let top: BTreeSet<PathBuf> = folders
            .iter()
            .filter(|folder| !folder.ancestors().skip(1).any(|above| folders.contains(above)))
            .cloned()
            .collect();
        for gone in self.followed.difference(&top) {
            // One that is gone from the disk is followed no more already.
            let _ = self.watcher.unwatch(gone);
        }
        let mut followed: BTreeSet<PathBuf> = top.intersection(&self.followed).cloned().collect();
        let mut more = false;
        for folder in top.difference(&self.followed) {
            match self.watcher.watch(folder, RecursiveMode::Recursive) {
                Ok(()) => {
                    followed.insert(folder.clone());
                    more = true;
                }
                // Gone since the look, and the next finds nothing there.
                Err(_) if !folder.exists() => {}
                Err(why) => return Err(io::Error::other(why)),
            }
        }
        self.followed = followed;
        Ok(more)
    }
}
