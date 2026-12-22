// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the chooser reads from the disk, each call on a thread of the
//! blocking pool: a folder's entries in batches, the folders under one for
//! the sidebar, and the checks an answer needs.

use std::ffi::OsString;
use std::fs::{self, Metadata, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use super::component::Cmd;
use crate::file::{FileError, FileKind, FileRef};
use crate::task::{Progress, Sender};
use crate::{DateTime, Reason, Text};

/// The first batch of a listing, small so that rows show at once.
const FIRST_BATCH: usize = 256;

/// The later batches, large so that a long folder is sorted few times.
const BATCH: usize = 4096;

/// How long entries wait for their batch to fill before they are sent, so
/// that a slow disk or share shows rows as it reads them.
const FIRST_WAIT: Duration = Duration::from_millis(50);
const WAIT: Duration = Duration::from_millis(500);

/// The most entries of one folder the chooser lists.
pub(super) const MOST_ENTRIES: usize = 200_000;

/// The most folders the sidebar shows under one.
const MOST_SUBFOLDERS: usize = 1000;

/// An entry of the folder shown.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    /// The name to show and sort by.
    pub(super) name: String,
    /// The name on the disk, which paths are made with: `name` stands in
    /// for bytes that are not UTF-8.
    pub(super) file: OsString,
    pub(super) folder: bool,
    pub(super) kind: FileKind,
    pub(super) size: u64,
    pub(super) modified: Option<DateTime>,
}

/// Whether a batch of `read` entries goes now, `waited` after the one
/// before; `sent` says whether there was one.
fn due(read: usize, sent: bool, waited: Duration) -> bool {
    let (most, wait) = if sent { (BATCH, WAIT) } else { (FIRST_BATCH, FIRST_WAIT) };
    read >= most || waited >= wait
}

/// The entries of one listing on their way to the chooser.
struct Batches<'a> {
    listing: u32,
    sender: &'a Sender<Cmd>,
    batch: Vec<Entry>,
    sent: usize,
    since: Instant,
}

impl Batches<'_> {
    fn count(&self) -> usize {
        self.sent + self.batch.len()
    }

    fn push(&mut self, entry: Entry) {
        self.batch.push(entry);
        if due(self.batch.len(), self.sent > 0, self.since.elapsed()) {
            self.send();
        }
    }

    fn send(&mut self) {
        self.sent += self.batch.len();
        self.sender.send(Cmd::Listed(self.listing, std::mem::take(&mut self.batch)));
        self.since = Instant::now();
    }
}

/// Reads `folder` and sends what it finds, a batch at a time, under the
/// number `listing`, by which the chooser drops what a folder it has left
/// still sends. It stops once the task is canceled.
pub(super) fn list(folder: &Path, listing: u32, sender: &Sender<Cmd>, progress: &Progress) {
    let mut files = FileRef::at(folder).children();
    let mut found_entries =
        Batches { listing, sender, batch: Vec::new(), sent: 0, since: Instant::now() };
    // Links are looked up after every other entry is sent: following one
    // into a network mount that does not answer never returns.
    let mut links = Vec::new();
    let mut failed = None;
    while let Some(found) = files.next_blocking() {
        if progress.is_canceled() {
            return;
        }
        match found {
            Ok(file) => match fs::symlink_metadata(file.path()) {
                Ok(own) if own.is_symlink() => links.push(file),
                own => found_entries.push(entry(&file, own.ok())),
            },
            // The folder itself cannot be read. One entry that cannot be
            // is left out, and the rest follow.
            Err(error) if found_entries.count() + links.len() == 0 => failed = Some(error),
            Err(_) => {}
        }
        if found_entries.count() + links.len() >= MOST_ENTRIES {
            break;
        }
    }
    let count = found_entries.count() + links.len();
    if count > 0 {
        failed = None;
    }
    if !links.is_empty() && !found_entries.batch.is_empty() {
        found_entries.send();
    }
    for link in links {
        if progress.is_canceled() {
            return;
        }
        found_entries.push(entry(&link, fs::metadata(link.path()).ok()));
    }
    found_entries.send();
    let full = count >= MOST_ENTRIES;
    sender.send(Cmd::Ended(listing, full, failed.map(|error: FileError| error.reason())));
}

/// The row of `file`, from what `metadata` says is there. It is not
/// [`FileRef::metadata_blocking`], which refuses a link that leads out of
/// the folder: a row grants nothing, and such a link is the folder or the
/// file it leads to.
fn entry(file: &FileRef, metadata: Option<Metadata>) -> Entry {
    let folder = metadata.as_ref().is_some_and(Metadata::is_dir);
    Entry {
        name: file.name(),
        file: file.path().file_name().unwrap_or_default().to_owned(),
        folder,
        kind: if folder { FileKind::Folder } else { file.kind() },
        size: metadata.as_ref().map_or(0, Metadata::len),
        modified: metadata.and_then(|metadata| metadata.modified().ok()).map(DateTime::of_system),
    }
}

/// The folders in `folder`, hidden ones too when `hidden`.
pub(super) fn subfolders(folder: &Path, hidden: bool) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|entry| hidden || !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .take(MOST_SUBFOLDERS)
        .collect();
    found.sort();
    found
}

/// The folders of the person's `home` that the sidebar lists after it.
const OF_HOME: [&str; 6] = ["Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos"];

/// The folders of [`OF_HOME`] that are in `home`.
pub(super) fn of_home(home: &Path) -> Vec<PathBuf> {
    OF_HOME.iter().map(|name| home.join(name)).filter(|path| path.is_dir()).collect()
}

/// Where a typed `path` leads: the folder to show, and the file to select
/// in it when the path names one. `.` and `..` are taken out of the path as
/// a shell's `cd` does, so that Up leaves the folder it names.
pub(super) fn look(path: &Path) -> (PathBuf, Option<OsString>) {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                plain.pop();
            }
            part => plain.push(part),
        }
    }
    if fs::metadata(&plain).is_ok_and(|metadata| !metadata.is_dir())
        && let (Some(folder), Some(name)) = (plain.parent(), plain.file_name())
    {
        return (folder.to_path_buf(), Some(name.to_owned()));
    }
    (plain, None)
}

/// What saving under `path` finds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Target {
    /// Nothing is there, and the folder takes new files.
    Free,
    /// A file is there.
    Taken,
    /// A folder is there.
    Folder,
    /// The save cannot go there, for this reason.
    Refused(Text),
}

/// Looks at where a save would go. Whether the folder takes a file is
/// found by making one of another name and removing it: permissions alone
/// do not say what a filesystem refuses.
pub(super) fn target(path: &Path) -> Target {
    static PROBES: AtomicU32 = AtomicU32::new(0);
    let found = fs::metadata(path);
    if found.as_ref().is_ok_and(fs::Metadata::is_dir) {
        return Target::Folder;
    }
    let Some(folder) = path.parent() else { return Target::Folder };
    let number = PROBES.fetch_add(1, Ordering::Relaxed);
    let probe = folder.join(format!(".dukui-save-{}-{number}", std::process::id()));
    if let Err(error) = OpenOptions::new().write(true).create_new(true).open(&probe) {
        return refused(error);
    }
    // A probe left behind is a hidden, empty file, which harms nothing.
    let _ = fs::remove_file(probe);
    match found {
        Ok(_) => Target::Taken,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Target::Free,
        Err(error) => refused(error),
    }
}

fn refused(error: io::Error) -> Target {
    Target::Refused(FileError::from(error).reason())
}

/// The files at `paths`, as the person's choice of them gives them. With
/// `there`, each must still be on the disk, as all but a name to save to
/// must.
pub(super) fn chosen(paths: Vec<PathBuf>, there: bool) -> Result<Vec<FileRef>, Text> {
    if there {
        for path in &paths {
            fs::metadata(path).map_err(|error| FileError::from(error).reason())?;
        }
    }
    Ok(paths.into_iter().map(FileRef::chosen).collect())
}

/// Makes the folder `name` in `folder`, and gives its path.
pub(super) fn new_folder(folder: &Path, name: &str) -> Result<PathBuf, Text> {
    match FileRef::at(folder).create_folder_blocking(name) {
        Ok(_) => Ok(folder.join(name)),
        Err(error) => Err(error.reason()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_goes_when_it_is_full_or_has_waited() {
        assert!(!due(1, false, Duration::ZERO));
        assert!(due(FIRST_BATCH, false, Duration::ZERO));
        assert!(due(1, false, FIRST_WAIT));
        assert!(!due(FIRST_BATCH, true, FIRST_WAIT));
        assert!(due(1, true, WAIT));
        assert!(due(BATCH, true, Duration::ZERO));
    }
}
