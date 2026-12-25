// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A folder for what a preview, or a program that runs one, keeps for a
//! while: what the app wrote, its pictures, and what was typed in it.
//!
//! It goes with the process that made it. That of one which was stopped, as
//! with Ctrl+C, goes as the next one of its name is made: a process holds a
//! file of its folder locked for as long as it runs.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

/// The file of a folder that its process holds locked.
const HELD: &str = "held";

/// A folder of this process's own among what is temporary, which goes with
/// this and with all that is in it.
#[derive(Debug)]
pub struct Folder {
    path: PathBuf,
    /// The lock, until this is dropped.
    held: Option<File>,
}

impl Folder {
    /// One whose name begins with `name`. Nobody else on the computer sees
    /// what is in it. Those of `name` that ended processes left are cleared
    /// away.
    ///
    /// # Errors
    ///
    /// When it cannot be made.
    pub fn new(name: &str) -> io::Result<Folder> {
        let within = std::env::temp_dir();
        let number = u64::from_le_bytes(sysapi::random::bytes()?);
        let path = within.join(format!("{name}-{number:016x}"));
        create_private(&path)?;
        let mut folder = Folder { path, held: None };
        // It has its name once it is locked, so that nobody takes it for one
        // that was left.
        let making = folder.path.join("making");
        let held = File::create_new(&making)?;
        held.lock()?;
        fs::rename(making, folder.path.join(HELD))?;
        folder.held = Some(held);
        remove_left(&within, name, &folder.path);
        Ok(folder)
    }

    /// Where it is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Windows removes no file that is open.
        drop(self.held.take());
        if let Err(error) = fs::remove_dir_all(&self.path) {
            eprintln!("{} stays: {error}", self.path.display());
        }
    }
}

/// Makes the folder `root`, which its owner alone may look into, for every
/// account shares the folder it is in. One that is there already is not this
/// process's to use.
#[cfg_attr(not(unix), expect(unused_mut, reason = "Windows gives each account a folder"))]
fn create_private(root: &Path) -> io::Result<()> {
    let mut make = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(root)
}

/// Removes from `within` the folders of `name` that processes left which
/// ended without doing so. `own` is this process's.
fn remove_left(within: &Path, name: &str, own: &Path) {
    let Ok(entries) = fs::read_dir(within) else { return };
    for entry in entries.flatten() {
        let root = entry.path();
        if is_numbered(&entry.file_name(), name) && root != own && is_left(&root, own) {
            // Another may be at it too, or it stays for the next.
            let _ = fs::remove_dir_all(root);
        }
    }
}

/// Whether a folder of `name` can be called `called`.
fn is_numbered(called: &OsStr, name: &str) -> bool {
    let number = called.to_str().and_then(|called| called.strip_prefix(name)?.strip_prefix('-'));
    number.is_some_and(|it| it.len() == 16 && it.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// Whether nobody holds the folder `root`, and it is of the person who has
/// `own`.
fn is_left(root: &Path, own: &Path) -> bool {
    let is_file = |file: &Path| fs::symlink_metadata(file).is_ok_and(|meta| meta.is_file());
    let held = root.join(HELD);
    is_of_same(root, own)
        && is_file(&held)
        && File::open(held).is_ok_and(|held| held.try_lock().is_ok())
}

/// Whether one person has the folders `one` and `other`. The temporary
/// folder of a Unix is everybody's.
#[cfg(unix)]
fn is_of_same(one: &Path, other: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;

    let owner = |path: &Path| {
        let folder = fs::symlink_metadata(path).ok().filter(fs::Metadata::is_dir)?;
        Some(folder.uid())
    };
    owner(one).is_some_and(|uid| owner(other) == Some(uid))
}

/// The temporary folder is the person's own.
#[cfg(not(unix))]
fn is_of_same(_: &Path, _: &Path) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_new_each_time_and_goes_with_what_is_in_it() {
        let [one, other] = [(); 2].map(|()| Folder::new("dukui-host-folder").unwrap());
        assert_ne!(one.path(), other.path());
        fs::write(one.path().join("a"), "").unwrap();
        let path = one.path().to_owned();
        drop(one);
        assert!(!path.exists() && other.path().exists());
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_on_the_computer_sees_what_is_in_it() {
        use std::os::unix::fs::PermissionsExt as _;

        let folder = Folder::new("dukui-host-own").unwrap();
        let mode = fs::metadata(folder.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn what_a_stopped_process_left_goes_as_the_next_of_its_name_is_made() {
        const NAME: &str = "dukui-host-left";
        let make = |name| Folder::new(name).unwrap();
        let (running, mut stopped) = (make(NAME), make(NAME));
        let mut other = make("dukui-host-left-else");
        // The system lets go of the lock of a process that is gone.
        drop((stopped.held.take(), other.held.take()));
        let being_made = std::env::temp_dir().join(format!("{NAME}-{:016x}", std::process::id()));
        fs::create_dir(&being_made).unwrap();
        let next = make(NAME);
        assert!(!stopped.path().exists());
        assert!(running.path().is_dir() && next.path().is_dir());
        assert!(other.path().is_dir(), "it is of another name");
        assert!(being_made.is_dir(), "nobody holds it yet");
        fs::remove_dir(being_made).unwrap();
        // There is nothing left for it to remove.
        std::mem::forget(stopped);
    }
}
