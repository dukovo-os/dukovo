// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A settings file read, and changed in one step that no other writer
//! comes between.
//!
//! [`change`] holds a lock while it reads the file, has the text changed,
//! writes a new file and puts it in the old one's place with one rename.
//! A reader finds the old file or the new one, never a part of either, and
//! a write that is cut leaves the old one.
//!
//! The lock is flock(2)'s, on a file of its own, `.windowd.json.lock` for
//! windowd.json ([`locked_by`]): the settings file cannot hold it, since
//! each change puts another file in its place. The lock's file stays, empty;
//! taking it away would let two writers each lock a file of that name.
//!
//! The new file is written in a folder of its own beside the old one,
//! `.windowd.json.new` ([`written_in`]), which is there for the one change.
//!
//! An app that has all of the person's files has the folder the settings
//! are in, to write, and runs as the person, so no mode keeps it from a
//! file there. It could open the new file, or give it a second name, before
//! it is the settings file, and write to it after. It could hold the lock
//! for good, put a link in the place of the lock's file, which no writer
//! follows, or take the file away under a writer. The app's view shows it
//! nothing at both names, whether or not they are there (systools'
//! `bundles::guarded`, ADR 1214).
//!
//! A writer may wait a second for another to finish, and writing to a disk
//! takes its own time, so a program that draws calls [`change`] on a thread
//! of its own.
//!
//! A symbolic link at the settings file's place, as a person has who keeps
//! their settings elsewhere, stays: the file it leads to is the one that
//! changes.

use std::fmt::Display;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, fchown};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use sysapi::dir::{self, Dir};

/// How many bytes a settings file has at the most: many times what a
/// person writes, and little enough to hold whole.
pub const FILE_MOST: u64 = 1024 * 1024;

/// How many symbolic links lead to the file at the most, which is how
/// many the kernel follows.
const LINKS_MOST: usize = 40;

/// How long a writer waits for another to finish, and how often it looks:
/// flock(2) has no wait that ends by itself.
const LOCK_WAIT: Duration = Duration::from_secs(1);
const LOCK_POLL: Duration = Duration::from_millis(10);

/// What a change made of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The file's text before it, if there was a file.
    pub before: Option<String>,
    /// Its text now.
    pub after: String,
}

/// The text of a file's `bytes`.
fn text_of(bytes: Vec<u8>) -> io::Result<String> {
    String::from_utf8(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not text in UTF-8"))
}

/// The text of the settings file `file`, or none if it is not there.
///
/// # Errors
///
/// Why it cannot be read: also that it is no file, is no text in UTF-8 or
/// has more than [`FILE_MOST`] bytes.
pub fn read(file: &Path) -> io::Result<Option<String>> {
    read_within(file, FILE_MOST)
}

/// As [`read`], of a file that has at most `most` bytes.
///
/// # Errors
///
/// As [`read`].
pub fn read_within(file: &Path, most: u64) -> io::Result<Option<String>> {
    // A named pipe there is not waited for.
    let opened = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(file);
    let opened = match opened {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        opened => opened?,
    };
    text_of(bytes_within(opened, most)?).map(Some)
}

/// The bytes of `file`, which is open: a regular file of at most `most`.
///
/// # Errors
///
/// Why it cannot be read: also that it is no file or has more.
pub fn bytes_within(file: File, most: u64) -> io::Result<Vec<u8>> {
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a file"));
    }
    let mut bytes = Vec::new();
    file.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(io::Error::other(format!("more than {most} bytes")));
    }
    Ok(bytes)
}

/// Writes `bytes` to `path` through a new file and a rename, for the person
/// alone: the folder has mode 0700 and the file 0600. For a file that one
/// program writes whole, which no other's change is to be kept of.
///
/// # Errors
///
/// Why it was not written. The old file is whole.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    };
    DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    fs::set_permissions(folder, Permissions::from_mode(0o700))?;
    let write = WRITES.fetch_add(1, Ordering::Relaxed);
    let beside = folder.join(format!(".{}.{}.{write}", name.to_string_lossy(), std::process::id()));
    // A file of this name is one a run that ended in the middle left.
    let _ = fs::remove_file(&beside);
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&beside)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&beside, path));
    if written.is_err() {
        // The failure is returned, and the old file is whole.
        let _ = fs::remove_file(&beside);
    }
    written
}

/// The file `file` leads to: itself, or what the symbolic links at its
/// place lead to, whether or not that is there.
fn led_to(file: &Path) -> io::Result<PathBuf> {
    let mut at = file.to_owned();
    for _ in 0..LINKS_MOST {
        match fs::symlink_metadata(&at) {
            Ok(found) if found.is_symlink() => {
                let target = fs::read_link(&at)?;
                at = at.parent().unwrap_or(Path::new("/")).join(target);
            }
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => return Ok(at),
        }
    }
    Err(io::Error::from_raw_os_error(libc::ELOOP))
}

/// The folder `path` is in, open, which is made if it is not there, for
/// its owner alone; and the file's name in it.
fn place_of(path: &Path) -> io::Result<(Dir, &str)> {
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
    let folder = folder.unwrap_or(Path::new("."));
    let name = path.file_name().and_then(|name| name.to_str());
    let name = name.ok_or_else(|| io::Error::other("its name is not text"))?;
    DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    // The folder itself may be reached through a link.
    let folder = fs::canonicalize(folder)?;
    let folder =
        folder.to_str().ok_or_else(|| io::Error::other("its folder's name is not text"))?;
    Ok((Dir::open(folder)?, name))
}

/// Takes the lock of the file `name` in `folder`, which holds until the
/// file that is returned is closed.
fn lock(folder: &Dir, name: &str, wait: Duration) -> io::Result<File> {
    let lock = locked_by(name);
    let opened = match folder.create_new(&lock, 0o600) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => folder.open_at(&lock, false),
        made => made,
    };
    let file = File::from(opened?);
    let deadline = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => thread::sleep(LOCK_POLL),
            Err(TryLockError::WouldBlock) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("another program is changing it and has not finished in {wait:?}"),
                ));
            }
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
}

/// The file, beside the settings file `name`, whose lock a writer of it
/// holds.
#[must_use]
pub fn locked_by(name: &str) -> String {
    format!(".{name}.lock")
}

/// The folder, beside the settings file `name`, that a new version of it is
/// written in.
#[must_use]
pub fn written_in(name: &str) -> String {
    format!(".{name}.new")
}

/// The new version of a settings file, in a folder of its own beside it,
/// which goes when this is dropped.
struct Beside<'a> {
    /// The settings file's folder and name.
    folder: &'a Dir,
    name: &'a str,
}

impl<'a> Beside<'a> {
    /// Writes `text` into a new file for the file `name` of `folder`, with
    /// the owner and the mode `old` has, if there is an old one, and has it
    /// on the disk. The lock of `name` is held, so that no other writer has
    /// the folder it is written in.
    fn written(
        folder: &'a Dir,
        name: &'a str,
        text: &str,
        old: Option<&libc::stat>,
    ) -> io::Result<Beside<'a>> {
        let own = written_in(name);
        // A writer that was cut left its folder.
        folder.remove_tree(&own, 0)?;
        folder.make(&own, 0o700)?;
        let beside = Beside { folder, name };
        let mode = if old.is_some() { 0o600 } else { 0o644 };
        let mut file = File::from(folder.dir_at(&own)?.create_new(name, mode)?);
        file.write_all(text.as_bytes())?;
        if let Some(old) = old {
            let new = dir::stat(&file)?;
            if (new.st_uid, new.st_gid) != (old.st_uid, old.st_gid) {
                fchown(&file, Some(old.st_uid), Some(old.st_gid)).map_err(|error| {
                    io::Error::new(error.kind(), format!("its owner cannot be kept: {error}"))
                })?;
            }
            sysapi::fs::set_mode(&file, old.st_mode & 0o7777)?;
        }
        file.sync_all()?;
        Ok(beside)
    }

    /// Puts the file in the settings file's place.
    fn place(self) -> io::Result<()> {
        self.folder.dir_at(written_in(self.name))?.move_to(self.name, self.folder, self.name)
    }
}

impl Drop for Beside<'_> {
    fn drop(&mut self) {
        // What failed is said already, and the old file is whole; the next
        // writer takes a folder away that stays.
        let _ = self.folder.remove_tree(written_in(self.name), 0);
    }
}

/// Writes the settings file `file` as `edit` makes it of its text, or of
/// none when it is not there. `edit` returns no text when nothing is to
/// be written, and a text that is as it was is not written either: then
/// the file stays, and there is no [`Change`]. The file keeps its owner
/// and its mode. Its folder is made if it is not there, for the person
/// alone.
///
/// The lock is held from the reading to the end, so `edit` does nothing
/// that waits. A lock another holds is waited for one second at the most.
///
/// # Errors
///
/// Why the file was not written, for the person to read, `edit`'s reason
/// among them. The file is as it was.
pub fn change(
    file: &Path,
    edit: impl FnOnce(Option<&str>) -> Result<Option<String>, String>,
) -> Result<Option<Change>, String> {
    change_within(file, LOCK_WAIT, edit)
}

/// [`change`], which waits `wait` for the lock.
fn change_within(
    file: &Path,
    wait: Duration,
    edit: impl FnOnce(Option<&str>) -> Result<Option<String>, String>,
) -> Result<Option<Change>, String> {
    rewrite(
        file,
        wait,
        |before, _| Ok(edit(before)?.filter(|after| Some(after.as_str()) != before)),
    )
}

/// Gives the settings file `file` a file of its own, with the same text,
/// owner and mode, if that file has a second name (a hard link), as a copy
/// of a home has that shares its files: whoever writes by the other name
/// then no longer writes the settings. Whether it had one.
///
/// # Errors
///
/// Why it still shares its file, for the person to read.
pub fn leave_one_name(file: &Path) -> Result<bool, String> {
    // Most files have one name, and then no lock is taken.
    if !fs::metadata(file).is_ok_and(|found| found.is_file() && found.nlink() > 1) {
        return Ok(false);
    }
    let again = |before: Option<&str>, old: Option<&libc::stat>| {
        Ok(before.filter(|_| old.is_some_and(|old| old.st_nlink > 1)).map(String::from))
    };
    rewrite(file, LOCK_WAIT, again).map(|change| change.is_some())
}

/// Puts a new file in the place of `file` with the text that `edit` makes of
/// the old one's text and of what the kernel says of it, under the lock,
/// which is waited for as long as `wait`. No text writes nothing.
fn rewrite(
    file: &Path,
    wait: Duration,
    edit: impl FnOnce(Option<&str>, Option<&libc::stat>) -> Result<Option<String>, String>,
) -> Result<Option<Change>, String> {
    let said = |why: &dyn Display| format!("{}: {why}", file.display());
    let real = led_to(file).map_err(|err| said(&err))?;
    let (folder, name) = place_of(&real).map_err(|err| said(&err))?;
    let _lock = lock(&folder, name, wait).map_err(|err| said(&err))?;
    let (before, old) = match folder.read(name, FILE_MOST) {
        Ok((bytes, old)) => (Some(text_of(bytes).map_err(|err| said(&err))?), Some(old)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (None, None),
        Err(error) => return Err(said(&error)),
    };
    let Some(after) = edit(before.as_deref(), old.as_ref()).map_err(|why| said(&why))? else {
        return Ok(None);
    };
    if after.len() as u64 > FILE_MOST {
        return Err(said(&format_args!("it would have more than {FILE_MOST} bytes")));
    }
    Beside::written(&folder, name, &after, old.as_ref())
        .and_then(Beside::place)
        .map_err(|err| said(&err))?;
    Ok(Some(Change { before, after }))
}

#[cfg(test)]
mod tests;
