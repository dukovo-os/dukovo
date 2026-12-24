// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The programs a watch gives, as files of their own.
//!
//! Cargo writes each build over the last. Windows lets nobody write to a
//! program that runs, and elsewhere the lines of the code that a running
//! program is in would be looked up in the next one. So each build's
//! programs are copied to a folder of their own, and the last two are kept:
//! the program that runs and the one that takes its place.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};

use app_build::{Context, Error, Result};

/// The watches of one project at a time: a preview and a run, for each of a
/// few machines.
const WATCHES_MOST: usize = 16;
/// The builds whose programs are kept.
const KEPT: u64 = 2;
/// The file in a watch's folder that is locked while it is there.
const LOCK: &str = "lock";

/// The folder of one watch's programs, which goes with it.
#[derive(Debug)]
pub(crate) struct Kept {
    folder: PathBuf,
    count: u64,
    /// Locked for as long as the folder is this watch's.
    _lock: File,
}

impl Kept {
    /// A folder below `folder` that no other watch has.
    pub(crate) fn new(folder: &Path) -> Result<Kept> {
        for number in 0..WATCHES_MOST {
            let folder = folder.join(number.to_string());
            let making = || format!("making {}", folder.display());
            fs::create_dir_all(&folder).context(making)?;
            let lock = File::create(folder.join(LOCK)).context(making)?;
            match lock.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(why)) => return Err(why).context(making),
            }
            let kept = Kept { folder, count: 0, _lock: lock };
            // A watch that was killed left its own here.
            kept.empty();
            return Ok(kept);
        }
        Err(Error::new(format!("{WATCHES_MOST} others already follow this project")))
    }

    /// Copies `programs`, and gives the copies.
    pub(crate) fn keep(&mut self, programs: &[PathBuf]) -> Result<Vec<PathBuf>> {
        self.count += 1;
        let folder = self.folder.join(self.count.to_string());
        fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
        let copy = |program: &PathBuf| {
            let to = folder.join(program.file_name().unwrap_or_default());
            fs::copy(program, &to).context(|| format!("copying {}", program.display()))?;
            Ok(to)
        };
        let copies = programs.iter().map(copy).collect::<Result<_>>()?;
        if let Some(old) = self.count.checked_sub(KEPT) {
            // One that still runs stays on Windows until the watch ends.
            let _ = fs::remove_dir_all(self.folder.join(old.to_string()));
        }
        Ok(copies)
    }

    /// Takes away what is in the folder, but for the lock.
    fn empty(&self) {
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            if entry.file_name() != LOCK {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        // The locked file stays, so that no two watches lock two files of
        // one name.
        self.empty();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;

    #[test]
    fn the_last_two_programs_are_kept_and_none_is_left_at_the_end() {
        let folder = Scratch::new("kept");
        folder.write("notes", "one");
        let program = [folder.at("notes")];
        let mut kept = Kept::new(&folder.at("watch")).unwrap();
        let first = kept.keep(&program).unwrap();
        folder.write("notes", "two");
        let second = kept.keep(&program).unwrap();
        let text = |path: &[PathBuf]| fs::read_to_string(&path[0]).ok();
        assert_eq!(text(&first).as_deref(), Some("one"), "it may still run");
        assert_eq!(text(&second).as_deref(), Some("two"));
        kept.keep(&program).unwrap();
        assert_eq!(text(&first), None);
        assert!(text(&second).is_some());
        drop(kept);
        assert_eq!(text(&second), None);
    }

    #[test]
    fn two_watches_of_a_project_have_a_folder_each() {
        let folder = Scratch::new("kept-two");
        folder.write("notes", "one");
        let mut one = Kept::new(&folder.at("watch")).unwrap();
        let first = one.keep(&[folder.at("notes")]).unwrap();
        let two = Kept::new(&folder.at("watch")).unwrap();
        assert!(first[0].is_file(), "the second took nothing of the first's");
        assert_ne!(one.folder, two.folder);
        drop(one);
        let three = Kept::new(&folder.at("watch")).unwrap();
        assert!(three.folder.ends_with("0"), "a folder is taken again");
    }
}
