// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a [`FileRef`](super::FileRef) finds its file again, and how a child
//! is kept inside its folder.
//!
//! The path is looked at first. Where it holds the same file, that is the
//! answer. Otherwise:
//!
//! - A file that docd(8) serves is whatever docd has under its name, since
//!   docd numbers all of them anew when it starts.
//! - A handle whose file has no name left, with a new file at the path, is
//!   an editor that saved by renaming a new file over the old: the new one
//!   is taken.
//! - The same file under the name of a backup, with a new file at the path,
//!   is an editor that renamed the old file aside before it wrote: the new
//!   one is taken.
//! - The same file under another name in the same folder was renamed: the
//!   new name is remembered. A file's number is given to another once it is
//!   removed. That cannot happen while a handle holds it; without one its
//!   creation time must be the same too, and a file of a filesystem that
//!   keeps none is not looked for.
//! - A handle still reads the file. The process keeps a bounded number of
//!   them (`held.rs`), so a file may have lost its own.
//! - With no handle, a new file at the path, where the old one is nowhere
//!   in the folder, is taken: a folder's grant is the right to whatever
//!   has that name in it.

use std::fs::{self, File, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::held::Held;
use super::{At, FileError, FileErrorKind, FileRef, Identity, Seen, known, system, within};

/// Where a call reaches the file.
pub(super) enum Located {
    /// At this path.
    Path(PathBuf, Metadata),
    /// Only through the handle kept open.
    Held(Arc<File>),
}

/// A handle on the regular file or folder at `path`, where it can be had.
/// Opening a pipe would wait for its other end.
fn keep_open(path: &Path) -> Option<Held> {
    within::reaches(path).ok()?;
    if system::waits(fs::metadata(path).ok()?.file_type()) {
        return None;
    }
    File::open(path).ok().map(Held::new)
}

/// Keeps the file at `path` open, which looked like `seen`, and says which it
/// is. Another file may have come there since it was looked at, and the one
/// that is held is the one a later call has to find again. What the file held
/// is still what was seen, so that a change since then is found.
pub(super) fn hold(path: &Path, seen: Seen) -> (Seen, Option<Held>) {
    let held = keep_open(path);
    let open = held.as_ref().and_then(Held::file).and_then(|file| file.metadata().ok());
    let identity = open.map_or(seen.identity, |metadata| Identity::of(&metadata));
    (Seen { identity, ..seen }, held)
}

/// Refuses `full`, a path below the folder `base`, when a link on the way
/// leads out of the folder.
pub(super) fn confined(base: &Path, full: &Path) -> Result<(), FileError> {
    let base = fs::canonicalize(base)?;
    let out = || FileError::of(FileErrorKind::Denied);
    let real = match fs::canonicalize(full) {
        Ok(real) => real,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // A link to nothing names a place this cannot check.
            if fs::symlink_metadata(full).is_ok_and(|metadata| metadata.is_symlink()) {
                return Err(out());
            }
            let parent = full.parent().ok_or_else(out)?;
            fs::canonicalize(parent)?
        }
        Err(error) => return Err(error.into()),
    };
    if real.starts_with(base) { Ok(()) } else { Err(out()) }
}

/// The path in the folder of `path` that holds the file `number`, where
/// the folder is on the disk `device`, if that is known, and the file was
/// made at `created`, if that is asked: one that is held open is told from
/// every other by its number alone.
pub(super) fn in_its_folder(
    path: &Path,
    device: Option<u64>,
    number: u64,
    created: Option<u64>,
) -> io::Result<Option<PathBuf>> {
    let Some(folder) = path.parent() else { return Ok(None) };
    let (on, _) = system::numbers(&fs::metadata(folder)?);
    if device.is_some_and(|device| device != on) {
        return Ok(None);
    }
    let is_it = |metadata: Metadata| {
        let found = Identity::of(&metadata);
        found.number == number
            && found.device == on
            && (created.is_none() || found.created == created)
    };
    for entry in fs::read_dir(folder)? {
        // Each is looked at, as Radix's listings carry no file numbers
        // (`DirEntryExt::ino` is a place in the listing there).
        let entry = entry?;
        if entry.metadata().is_ok_and(is_it) {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// Whether `other`, in the folder of `path`, has the name an editor gives
/// the old file of `path` as it saves a new one: `notes.txt~`,
/// `notes.txt.~2~` or `notes.txt.bak`.
fn is_backup(other: &Path, path: &Path) -> bool {
    let (Some(other), Some(name)) = (other.file_name(), path.file_name()) else { return false };
    other
        .as_encoded_bytes()
        .strip_prefix(name.as_encoded_bytes())
        .is_some_and(|ending| ending.ends_with(b"~") || ending == b".bak")
}

impl FileRef {
    /// The path calls use: of its own, or below a folder that is itself
    /// found first, with the way down checked.
    pub(super) fn current_path(&self) -> Result<PathBuf, FileError> {
        let at = self.state().at.clone();
        match at {
            At::Path(path) => within::reaches(&path).map(|()| path),
            At::Under(folder, relative) => {
                let base = folder.folder_path()?;
                let full = base.join(relative);
                confined(&base, &full)?;
                Ok(full)
            }
        }
    }

    /// The path of this folder, to make or find something in it.
    pub(super) fn folder_path(&self) -> Result<PathBuf, FileError> {
        match self.locate()? {
            Located::Path(path, metadata) if metadata.is_dir() => Ok(path),
            _ => Err(FileError::of(FileErrorKind::NotFound)),
        }
    }

    /// What the system's `error` means for this file: a file the person
    /// handed over that the app never saw is one its sandbox hides.
    pub(super) fn refused(&self, error: io::Error) -> FileError {
        let unseen = self.0.handed && self.identity().is_none();
        if unseen && error.kind() == io::ErrorKind::NotFound {
            return FileError::of(FileErrorKind::Denied);
        }
        error.into()
    }

    /// Takes the file at `path` as this one, which looked like `metadata`.
    pub(super) fn take(&self, path: &Path, metadata: &Metadata) {
        // A folder's child holds no descriptor, however many are listed.
        let alone = matches!(self.state().at, At::Path(_));
        let seen = Seen::of(metadata);
        let (seen, held) = if self.0.handed && alone { hold(path, seen) } else { (seen, None) };
        let before = self.identity();
        if let Some(before) = before
            && before != seen.identity
        {
            known::replaced(before, seen.identity);
        }
        let mut state = self.state();
        state.see(seen);
        state.held = held;
    }

    /// Remembers that the file is at `path`, in the folder it was in.
    pub(super) fn moved_to(&self, path: &Path) {
        let Some(name) = path.file_name() else { return };
        match &mut self.state().at {
            At::Path(old) => *old = path.to_path_buf(),
            At::Under(_, relative) => relative.set_file_name(name),
        }
    }

    /// Where the file is now.
    pub(super) fn locate(&self) -> Result<Located, FileError> {
        let path = self.current_path()?;
        let handle = self.handle();
        let found = fs::metadata(&path);
        let Some(identity) = self.identity() else {
            let metadata = found.map_err(|error| self.refused(error))?;
            self.take(&path, &metadata);
            return Ok(Located::Path(path, metadata));
        };
        let now = match found {
            Ok(metadata) if Identity::of(&metadata) == identity => {
                self.state().see(Seen::of(&metadata));
                return Ok(Located::Path(path, metadata));
            }
            Ok(metadata) if self.served_by().is_some() => {
                self.take(&path, &metadata);
                return Ok(Located::Path(path, metadata));
            }
            Ok(metadata) => Some(metadata),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        // A file with no name left is in no folder, whatever has its number.
        let mut replaced = handle
            .as_ref()
            .is_some_and(|handle| handle.metadata().is_ok_and(|held| system::is_nameless(&held)));
        let created = identity.created.filter(|_| handle.is_none());
        let renamed = if replaced || (handle.is_none() && created.is_none()) {
            None
        } else {
            match in_its_folder(&path, Some(identity.device), identity.number, created) {
                // The handle answers reads even where the folder cannot be
                // listed.
                Err(error) if handle.is_none() => return Err(error.into()),
                found => found.unwrap_or_default(),
            }
        };
        replaced |= renamed.as_ref().is_some_and(|renamed| is_backup(renamed, &path));
        if let Some(renamed) = renamed
            && !replaced
        {
            let metadata = fs::metadata(&renamed)?;
            self.moved_to(&renamed);
            // A link's new name is checked as its old one was.
            return Ok(Located::Path(self.current_path()?, metadata));
        }
        match (handle, now) {
            (handle, Some(metadata)) if replaced || handle.is_none() => {
                self.take(&path, &metadata);
                Ok(Located::Path(path, metadata))
            }
            (Some(handle), _) => Ok(Located::Held(handle)),
            (None, _) => Err(FileError::of(FileErrorKind::NotFound)),
        }
    }

    /// The path a write, a rename or a removal changes. A file that can
    /// only be read through its handle has none. A name nothing was ever
    /// seen at is where a new file goes.
    pub(super) fn locate_for_change(&self) -> Result<PathBuf, FileError> {
        if self.identity().is_none() {
            let path = self.current_path()?;
            match fs::metadata(&path) {
                Ok(metadata) => self.take(&path, &metadata),
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(path),
                Err(error) => return Err(error.into()),
            }
        }
        match self.locate()? {
            Located::Path(path, _) => Ok(path),
            Located::Held(_) => Err(FileError::of(FileErrorKind::NotFound)),
        }
    }
}
