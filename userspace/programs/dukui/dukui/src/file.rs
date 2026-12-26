// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files (section 20.6 of the design): [`FileRef`], the right to one file
//! or to a folder and what is in it, [`FileToken`], which keeps that right
//! for a later session, and [`FileError`], why a call failed.
//!
//! A `FileRef` follows its file rather than its path. It keeps the path,
//! the file's [`Identity`] once it is known, and, for a file the person
//! handed over, a handle open for reading (`held.rs`). Each call opens the
//! path and compares; where the path names another file or none, a read
//! goes through the handle, and a change looks for the file in its own
//! folder. That lookup is in `follow.rs`, and when a call reaches the wrong
//! file or none, start there. `known.rs` says which `FileRef`s are equal.
//!
//! Calls that wait have two forms: an async one, which runs on the
//! blocking pool as the app's own job at the calling task's priority
//! (`job.rs`), and a blocking twin for code already on that pool. Neither
//! is called from `view` or `run`.

mod error;
mod follow;
mod handle;
mod held;
mod job;
mod kind;
mod known;
mod listing;
mod path;
#[cfg_attr(not(unix), path = "file/elsewhere.rs")]
mod system;
#[cfg(test)]
pub(crate) mod tests;
mod token;
pub(crate) mod uri;
pub(crate) mod watch;
pub(crate) mod within;

use std::fmt;
use std::fs::{self, File, Metadata, OpenOptions};
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;

use dukui_platform::files::write_whole;

use crate::DateTime;
pub use dukui_platform::files::FileErrorKind;
pub use error::FileError;
pub use handle::{Access, FileHandle};
use held::Held;
use job::on_pool;
pub use kind::FileKind;
use known::Known;
pub use listing::Files;
pub use path::RelativePath;
pub(crate) use path::is_name;
pub use token::FileToken;
pub use watch::FileChange;

/// Limits how much `read` takes into memory. A larger file is read in parts,
/// through [`FileRef::open`].
pub const READ_MOST: u64 = 1 << 30;

/// What tells one file from every other: its filesystem's device, its
/// number there, and when it was made, since a filesystem gives the number
/// of a removed file to a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Identity {
    device: u64,
    number: u64,
    /// In nanoseconds from 1970, where the filesystem keeps it.
    created: Option<u64>,
}

impl Identity {
    fn of(metadata: &Metadata) -> Identity {
        let created = metadata.created().ok();
        let created = created.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
        let (device, number) = system::numbers(metadata);
        Identity {
            device,
            number,
            created: created.and_then(|since| u64::try_from(since.as_nanos()).ok()),
        }
    }
}

/// What a call saw of a file without reading it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    identity: Identity,
    is_folder: bool,
    size: u64,
    /// When its content last changed, in seconds and nanoseconds.
    changed: (i64, i64),
}

impl Seen {
    fn of(metadata: &Metadata) -> Seen {
        Seen {
            identity: Identity::of(metadata),
            is_folder: metadata.is_dir(),
            size: metadata.len(),
            changed: system::changed(metadata),
        }
    }
}

/// What two `FileRef`s are compared by, fixed when each is made so that it
/// can key a map.
enum Key {
    File(Known),
    Path(PathBuf),
}

impl Key {
    /// The number of a known file, or the path of one not looked at.
    fn parts(&self) -> Result<usize, &Path> {
        match self {
            Key::File(known) => Ok(known.number()),
            Key::Path(path) => Err(path),
        }
    }
}

/// Where a file is.
#[derive(Clone)]
enum At {
    /// At a path of its own.
    Path(PathBuf),
    /// Inside a folder, under the folder's grant: the names below it.
    Under(FileRef, PathBuf),
}

struct State {
    at: At,
    /// What the last call that looked saw.
    seen: Option<Seen>,
    /// How many times a call saw other content than the one before.
    changes: u32,
    /// Kept open for a file the person handed over, so that it can be read
    /// whatever becomes of its path.
    held: Option<Held>,
}

impl State {
    fn see(&mut self, seen: Seen) {
        if self.seen.is_some_and(|before| before != seen) {
            self.changes = self.changes.wrapping_add(1);
        }
        self.seen = Some(seen);
    }
}

struct Inner {
    key: Key,
    /// What was seen when this was made.
    made: Option<Seen>,
    /// Whether the person handed the file over, by choosing, dropping,
    /// pasting or opening it.
    handed: bool,
    state: Mutex<State>,
}

/// Gives the right to read or write one file, or a folder and everything in
/// it (section 20.6). Cloning it is cheap, and it moves into tasks and onto
/// the pools like any value.
///
/// Two are equal when they name the same file. A `FileRef` of a chosen or
/// opened file, of a folder's child, of a created file or of a reopened
/// [`FileToken`] knows its file from the start and is equal to every other
/// that does, whatever the file's path has become, and however often the
/// app has saved it meanwhile. A new file that another program put in the
/// place of the old one, as many editors save, is another file until a call
/// of the older `FileRef` has met it and follows it: one made of it before
/// that is not equal to the older one, and one made after it is. One made
/// from a path alone ([`FileRef::at`], a drop, a paste) has not looked at
/// the disk, and is equal only to one made from the same path in the same
/// way. What a `FileRef` is equal to never changes, so it can key a map.
#[derive(Clone)]
pub struct FileRef(Arc<Inner>);

impl PartialEq for FileRef {
    fn eq(&self, other: &FileRef) -> bool {
        self.0.key.parts() == other.0.key.parts()
    }
}

impl Eq for FileRef {}

impl Hash for FileRef {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.key.parts().hash(state);
    }
}

/// The name alone: a path can say more about the person than a log may.
impl fmt::Debug for FileRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("FileRef").field(&self.name()).finish()
    }
}

impl From<&FileRef> for FileRef {
    fn from(file: &FileRef) -> FileRef {
        file.clone()
    }
}

impl FileRef {
    /// Which file this is, for a digest: its number in this run of the app,
    /// or the path of one that was not looked at.
    pub(crate) fn identity_text(&self) -> String {
        format!("{:?}", self.0.key.parts())
    }

    /// A file or folder of the app's own, by its path, such as one in
    /// [`app::data_folder`](crate::app). Nothing is read until a call is
    /// made.
    #[must_use]
    pub fn at(path: impl Into<PathBuf>) -> FileRef {
        FileRef::unseen(path.into(), false)
    }

    /// A file the person handed over, by its path. Nothing is read until a
    /// call is made, since a drop's files are made on the UI thread.
    pub(crate) fn handed(path: PathBuf) -> FileRef {
        FileRef::unseen(path, true)
    }

    fn unseen(path: PathBuf, handed: bool) -> FileRef {
        let key = Key::Path(path.clone());
        let state = State { at: At::Path(path), seen: None, changes: 0, held: None };
        FileRef(Arc::new(Inner { key, made: None, handed, state: Mutex::new(state) }))
    }

    /// A file that has been seen on the disk.
    fn seen(at: At, seen: Seen, handed: bool) -> FileRef {
        let held = match &at {
            At::Path(path) if handed => follow::keep_open(path),
            _ => None,
        };
        FileRef::known(at, seen, handed, held)
    }

    fn known(at: At, seen: Seen, handed: bool, held: Option<Held>) -> FileRef {
        let (key, made) = (Key::File(Known::of(seen.identity)), Some(seen));
        let state = State { at, seen: made, changes: 0, held };
        FileRef(Arc::new(Inner { key, made, handed, state: Mutex::new(state) }))
    }

    /// A file or folder the person chose in DukUI's chooser, which holds
    /// what a handed file holds. It reads the disk, so it is made on the
    /// blocking pool. A name chosen to save to has no file yet.
    pub(crate) fn chosen(path: PathBuf) -> FileRef {
        match fs::metadata(&path) {
            Ok(metadata) => FileRef::seen(At::Path(path), Seen::of(&metadata), true),
            Err(_) => FileRef::handed(path),
        }
    }

    /// A file or folder the person opened with the app in another process,
    /// which had it at `path` and gave this one `handle`.
    pub(crate) fn passed(path: PathBuf, handle: File) -> FileRef {
        let Ok(metadata) = handle.metadata() else { return FileRef::chosen(path) };
        FileRef::known(At::Path(path), Seen::of(&metadata), true, Some(Held::new(handle)))
    }

    /// The handle kept open for a file the person handed over, if there
    /// still is one.
    pub(crate) fn handle(&self) -> Option<Arc<File>> {
        self.state().held.as_ref().and_then(Held::file)
    }

    /// The child `relative` of this folder.
    fn under(&self, relative: PathBuf, seen: Seen) -> FileRef {
        FileRef::seen(At::Under(self.clone(), relative), seen, self.0.handed)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Each change under the lock leaves the state whole.
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The path as it was last seen, without reading anything: for another
    /// program that the app starts and that knows files by their paths. The
    /// app itself keeps the `FileRef`, which follows the file when it is
    /// moved.
    #[must_use]
    pub fn path(&self) -> PathBuf {
        let at = self.state().at.clone();
        match at {
            At::Path(path) => path,
            At::Under(folder, relative) => folder.path().join(relative),
        }
    }

    /// Names what the file holds as far as any call has seen: it is another
    /// once a call wrote the file or found it changed, and nothing is read
    /// for it.
    pub(crate) fn content_key(&self) -> String {
        let changes = self.state().changes;
        format!("{:?}:{:?}:{changes}", self.0.key.parts().err(), self.0.made)
    }

    fn identity(&self) -> Option<Identity> {
        self.state().seen.map(|seen| seen.identity)
    }

    /// The name to show: the file's own, with no folder before it.
    #[must_use]
    pub fn name(&self) -> String {
        let path = self.path();
        let name = path.file_name().unwrap_or(path.as_os_str());
        name.to_string_lossy().into_owned()
    }

    /// What the file holds, from its name, without reading it. A folder
    /// made from a path alone is [`FileKind::Folder`] once a call has seen
    /// it.
    #[must_use]
    pub fn kind(&self) -> FileKind {
        if self.state().seen.is_some_and(|seen| seen.is_folder) {
            return FileKind::Folder;
        }
        FileKind::of_name(self.path().file_name().unwrap_or_default())
    }

    /// The names from this folder down to `child`, or `None` when `child`
    /// is not inside it, or has a name that is not UTF-8. Reads nothing.
    #[must_use]
    pub fn path_of(&self, child: &FileRef) -> Option<RelativePath> {
        let inside = child.path().strip_prefix(self.path()).ok()?.to_str()?.to_owned();
        RelativePath::new(inside).ok()
    }

    /// A token that opens this file again in a later session.
    #[must_use]
    pub fn keep(&self) -> FileToken {
        FileToken::new(self.path(), self.identity())
    }

    /// The file's size and times.
    ///
    /// # Errors
    ///
    /// [`FileError`] when the file is gone or the system refuses.
    pub async fn metadata(&self) -> Result<FileInfo, FileError> {
        let file = self.clone();
        on_pool(move || file.metadata_blocking()).await
    }

    /// [`FileRef::metadata`], on a thread of the blocking pool.
    ///
    /// # Errors
    ///
    /// As [`FileRef::metadata`].
    pub fn metadata_blocking(&self) -> Result<FileInfo, FileError> {
        let metadata = match self.locate()? {
            follow::Located::Path(_, metadata) => metadata,
            follow::Located::Held(handle) => handle.metadata()?,
        };
        Ok(FileInfo::new(&metadata, self.kind()))
    }

    /// The whole file, for files that fit in memory.
    ///
    /// # Errors
    ///
    /// [`FileError`] when the file cannot be read, and of the kind
    /// [`FileErrorKind::TooLarge`] past [`READ_MOST`] bytes.
    pub async fn read(&self) -> Result<Vec<u8>, FileError> {
        let file = self.clone();
        on_pool(move || file.read_blocking()).await
    }

    /// [`FileRef::read`], on a thread of the blocking pool.
    ///
    /// # Errors
    ///
    /// As [`FileRef::read`].
    pub fn read_blocking(&self) -> Result<Vec<u8>, FileError> {
        self.read_at_most(READ_MOST)
    }

    /// The whole file, refused past `most` bytes.
    pub(crate) fn read_at_most(&self, most: u64) -> Result<Vec<u8>, FileError> {
        let file = self.open_for_reading()?;
        let size = file.metadata()?.len();
        if size > most {
            return Err(FileError::of(FileErrorKind::TooLarge));
        }
        read_whole(&file, size, most)
    }

    /// Writes `bytes` as the whole file: a new copy, renamed into its
    /// place, so the old file stays whole if anything fails.
    ///
    /// # Errors
    ///
    /// [`FileError`] when the file cannot be written.
    pub async fn write(&self, bytes: impl Into<Vec<u8>>) -> Result<(), FileError> {
        let (file, bytes) = (self.clone(), bytes.into());
        on_pool(move || file.write_blocking(&bytes)).await
    }

    /// [`FileRef::write`], on a thread of the blocking pool.
    ///
    /// # Errors
    ///
    /// As [`FileRef::write`].
    pub fn write_blocking(&self, bytes: &[u8]) -> Result<(), FileError> {
        let path = self.locate_for_change()?;
        only_a_file(&path)?;
        write_whole(&path, bytes).map_err(|error| self.refused(error))?;
        // The copy is another file at the same path, which is this one
        // from here on.
        let metadata = fs::metadata(&path)?;
        self.take(&path, &metadata);
        Ok(())
    }

    /// Opens the file to be read, written or appended to in parts.
    ///
    /// # Errors
    ///
    /// [`FileError`] when the file cannot be opened that way.
    pub async fn open(&self, access: Access) -> Result<FileHandle, FileError> {
        let file = self.clone();
        on_pool(move || file.open_blocking(access)).await
    }

    /// [`FileRef::open`], on a thread of the blocking pool.
    ///
    /// # Errors
    ///
    /// As [`FileRef::open`].
    pub fn open_blocking(&self, access: Access) -> Result<FileHandle, FileError> {
        let file = match access {
            Access::Read => self.open_for_reading()?,
            Access::ReadWrite | Access::Append => {
                let path = self.locate_for_change()?;
                let mut options = OpenOptions::new();
                match access {
                    Access::Append => options.append(true),
                    _ => options.read(true).write(true),
                };
                // A name the person chose to save to has no file yet.
                options.create(self.identity().is_none());
                only_a_file(&path)?;
                Arc::new(options.open(path).map_err(|error| self.refused(error))?)
            }
        };
        Ok(FileHandle::new(file, access))
    }

    /// The regular file itself, open for reading. A pipe or a device
    /// would hold a pool thread for good, so it is refused before it is
    /// opened.
    fn open_for_reading(&self) -> Result<Arc<File>, FileError> {
        let file = match self.locate()? {
            follow::Located::Path(path, metadata) if metadata.is_file() => {
                Arc::new(File::open(path)?)
            }
            follow::Located::Held(handle) if handle.metadata()?.is_file() => handle,
            _ => return Err(FileError::of(FileErrorKind::Other)),
        };
        Ok(file)
    }

    /// The files and folders in this folder, in no set order.
    #[must_use]
    pub fn children(&self) -> Files {
        Files::new(self.clone())
    }

    /// Makes a new, empty file `name` in this folder.
    ///
    /// # Errors
    ///
    /// [`FileError`] of the kind [`FileErrorKind::Exists`] when the name
    /// is taken, [`FileErrorKind::Denied`] when `name` is not one name.
    pub async fn create(&self, name: impl Into<String>) -> Result<FileRef, FileError> {
        let (folder, name) = (self.clone(), name.into());
        on_pool(move || folder.create_blocking(&name)).await
    }

    /// [`FileRef::create`], on a thread of the blocking pool.
    ///
    /// # Errors
    ///
    /// As [`FileRef::create`].
    pub fn create_blocking(&self, name: &str) -> Result<FileRef, FileError> {
        let path = self.new_entry(name)?;
        let made = OpenOptions::new().write(true).create_new(true).open(path)?;
        Ok(self.under(name.into(), Seen::of(&made.metadata()?)))
    }

    /// Makes a new folder `name` in this folder.
    ///
    /// # Errors
    ///
    /// As [`FileRef::create`].
    pub async fn create_folder(&self, name: impl Into<String>) -> Result<FileRef, FileError> {
        let (folder, name) = (self.clone(), name.into());
        on_pool(move || folder.create_folder_blocking(&name)).await
    }

    /// [`FileRef::create_folder`], on a thread of the blocking pool.
    ///
    /// # Errors
    ///
    /// As [`FileRef::create`].
    pub fn create_folder_blocking(&self, name: &str) -> Result<FileRef, FileError> {
        let path = self.new_entry(name)?;
        fs::create_dir(&path)?;
        Ok(self.under(name.into(), Seen::of(&fs::symlink_metadata(&path)?)))
    }

    /// Where a new entry `name` of this folder goes.
    fn new_entry(&self, name: &str) -> Result<PathBuf, FileError> {
        if !path::is_name(name) {
            return Err(FileError::of(FileErrorKind::Denied));
        }
        Ok(self.folder_path()?.join(name))
    }

    /// The file or folder at `path` inside this folder.
    ///
    /// # Errors
    ///
    /// [`FileError`] of the kind [`FileErrorKind::NotFound`] when nothing
    /// is there, and [`FileErrorKind::Denied`] when a link on the way
    /// leads out of the folder.
    pub async fn child(&self, path: RelativePath) -> Result<FileRef, FileError> {
        let folder = self.clone();
        on_pool(move || folder.child_blocking(&path)).await
    }

    /// [`FileRef::child`], on a thread of the blocking pool.
    ///
    /// # Errors
    ///
    /// As [`FileRef::child`].
    pub fn child_blocking(&self, path: &RelativePath) -> Result<FileRef, FileError> {
        let base = self.folder_path()?;
        let full = base.join(path.as_str());
        follow::confined(&base, &full)?;
        Ok(self.under(path.as_str().into(), Seen::of(&fs::metadata(full)?)))
    }

    /// Gives the file a new name in its folder, under a folder's grant or
    /// for a file of the app's own.
    ///
    /// # Errors
    ///
    /// [`FileError`] of the kind [`FileErrorKind::Exists`] when the name
    /// is taken, and [`FileErrorKind::Denied`] for a file the person
    /// handed over alone.
    pub async fn rename(&self, name: impl Into<String>) -> Result<(), FileError> {
        let (file, name) = (self.clone(), name.into());
        on_pool(move || file.rename_blocking(&name)).await
    }

    /// [`FileRef::rename`], on a thread of the blocking pool.
    ///
    /// # Errors
    ///
    /// As [`FileRef::rename`].
    pub fn rename_blocking(&self, name: &str) -> Result<(), FileError> {
        self.may_change_its_folder()?;
        if !path::is_name(name) {
            return Err(FileError::of(FileErrorKind::Denied));
        }
        let from = self.locate_for_change()?;
        let to = from.with_file_name(name);
        rename_to_a_free_name(&from, &to)?;
        self.moved_to(&to);
        Ok(())
    }

    /// Removes the file, or the empty folder, for good.
    ///
    /// # Errors
    ///
    /// As [`FileRef::rename`].
    pub async fn delete(&self) -> Result<(), FileError> {
        let file = self.clone();
        on_pool(move || file.delete_blocking()).await
    }

    /// [`FileRef::delete`], on a thread of the blocking pool.
    ///
    /// # Errors
    ///
    /// As [`FileRef::rename`].
    pub fn delete_blocking(&self) -> Result<(), FileError> {
        self.may_change_its_folder()?;
        let path = self.locate_for_change()?;
        // A link is removed, never what it names.
        if fs::symlink_metadata(&path)?.is_dir() {
            fs::remove_dir(path)?;
        } else {
            fs::remove_file(path)?;
        }
        Ok(())
    }

    /// A file handed over alone carries no right to its folder.
    fn may_change_its_folder(&self) -> Result<(), FileError> {
        let alone = matches!(self.state().at, At::Path(_));
        if self.0.handed && alone {
            return Err(FileError::of(FileErrorKind::Denied));
        }
        Ok(())
    }
}

/// Refuses a pipe, a device or a folder at `path`: opening one may wait for
/// good, and a write would put a file in its place.
fn only_a_file(path: &Path) -> Result<(), FileError> {
    if fs::metadata(path).is_ok_and(|metadata| !metadata.is_file()) {
        return Err(FileError::of(FileErrorKind::Other));
    }
    Ok(())
}

/// Renames `from` to `to`, unless something is there. A second link to a
/// file refuses a taken name in one step; a folder, and a filesystem
/// without links, can only look first.
fn rename_to_a_free_name(from: &Path, to: &Path) -> io::Result<()> {
    if fs::symlink_metadata(from)?.is_file() {
        match fs::hard_link(from, to) {
            Ok(()) => return fs::remove_file(from),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(error),
            Err(_) => {}
        }
    }
    match fs::symlink_metadata(to) {
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::rename(from, to),
        Err(error) => Err(error),
    }
}

/// Reads `file`, `size` bytes when it was looked at, from its start,
/// without moving the offset others share. A file that grows is refused
/// once it passes `most`.
fn read_whole(file: &File, size: u64, most: u64) -> Result<Vec<u8>, FileError> {
    const PART: usize = 64 << 10;
    let full = || FileError::of(FileErrorKind::TooLarge);
    let mut bytes = Vec::new();
    // The one byte more lets the last read find the end without growing.
    let expected = usize::try_from(size).map_err(|_| full())?.saturating_add(1);
    bytes.try_reserve_exact(expected).map_err(|_| full())?;
    let mut part = vec![0; PART];
    loop {
        let read = match system::read_at(file, &mut part, bytes.len() as u64) {
            Ok(0) => return Ok(bytes),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        if (bytes.len() + read) as u64 > most {
            return Err(full());
        }
        bytes.try_reserve(read).map_err(|_| full())?;
        bytes.extend_from_slice(&part[..read]);
    }
}

/// Holds what the system says of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileInfo {
    size: u64,
    modified: Option<DateTime>,
    created: Option<DateTime>,
    kind: FileKind,
    is_folder: bool,
}

impl FileInfo {
    fn new(metadata: &Metadata, kind: FileKind) -> FileInfo {
        let time = |time: io::Result<_>| time.ok().map(DateTime::of_system);
        FileInfo {
            size: metadata.len(),
            modified: time(metadata.modified()),
            created: time(metadata.created()),
            kind: if metadata.is_dir() { FileKind::Folder } else { kind },
            is_folder: metadata.is_dir(),
        }
    }

    /// The size in bytes.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.size
    }

    /// When the content last changed, where the filesystem keeps it.
    #[must_use]
    pub fn modified(&self) -> Option<DateTime> {
        self.modified
    }

    /// When the file was made, where the filesystem keeps it.
    #[must_use]
    pub fn created(&self) -> Option<DateTime> {
        self.created
    }

    /// What the file holds, as [`FileRef::kind`].
    #[must_use]
    pub fn kind(&self) -> FileKind {
        self.kind
    }

    /// Whether it is a folder.
    #[must_use]
    pub fn is_folder(&self) -> bool {
        self.is_folder
    }
}
