// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Watching a folder, and the way to it.
//!
//! A folder tells of the names in it and of itself. That a folder above it
//! was moved, or that a drive was attached over it or taken away, it does
//! not tell. So each folder on the way is watched too: for being moved
//! itself, and, where a drive is attached in it, for the names in it, since
//! the folder of a drive comes and goes with the drive.

use std::collections::HashSet;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;

use sysapi::watch::{Changed, Watch, Watched};

use crate::drives::is_attached_at;
use crate::names::Name;

/// What changed, to be looked at.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Changes {
    /// Rows to look at.
    pub(super) names: HashSet<Name>,
    /// Whether any row may have changed.
    pub(super) any: bool,
    /// Whether the folder itself changed, or the way to it.
    pub(super) itself: bool,
    /// Whether a watch ended, so that a new one is needed.
    pub(super) ended: bool,
}

impl Changes {
    pub(super) fn is_empty(&self) -> bool {
        *self == Changes::default()
    }
}

/// The watch of a folder.
#[derive(Debug)]
pub(super) struct Watching {
    watch: Watch,
    /// The folder's own; none while it is waited for.
    own: Option<Watched>,
}

impl Watching {
    /// Watches the folder at `path`.
    pub(super) fn of(path: &str) -> io::Result<Watching> {
        let watch = Watch::new()?;
        let own = watch.folder_and_files(Path::new(path))?;
        watch_way(&watch, Path::new(path));
        Ok(Watching { watch, own: Some(own) })
    }

    /// Watches for `path` to be there, or to be another than it is.
    pub(super) fn for_return(path: &str) -> io::Result<Watching> {
        let watch = Watch::new()?;
        let path = Path::new(path);
        // Closed to the person, or a file: its rights may change.
        let _ = watch.file(path);
        let above = path.ancestors().skip(1).find(|folder| watch.folder(folder).is_ok());
        above.into_iter().for_each(|above| watch_way(&watch, above));
        Ok(Watching { watch, own: None })
    }

    /// Adds what changed since it was last asked to `changes`.
    pub(super) fn gather(&self, changes: &mut Changes) {
        let Ok(found) = self.watch.changes() else {
            (changes.any, changes.ended) = (true, true);
            return;
        };
        for changed in found {
            match changed {
                Changed::Any => changes.any = true,
                Changed::Ended(_) => changes.ended = true,
                Changed::Of(watched, Some(name)) if self.own == Some(watched) => {
                    // A name that is no text has no row.
                    changes.names.extend(name.to_str().map(Name::from));
                }
                Changed::Of(..) | Changed::Written(_) => changes.itself = true,
            }
        }
    }
}

impl AsFd for Watching {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.watch.as_fd()
    }
}

/// Watches the folders that `path` is in. One that may not be watched is
/// not: its changes show when somebody asks for the folder again.
fn watch_way(watch: &Watch, path: &Path) {
    for (inner, folder) in path.ancestors().zip(path.ancestors().skip(1)) {
        let _ = if is_attached_at(inner) { watch.folder(folder) } else { watch.file(folder) };
    }
}
