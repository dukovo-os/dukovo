// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a file was when a document was read from it or written to it, so
//! that a later write never goes over what another program put there
//! meanwhile (section 21.4 of the design).

use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::Path;
use std::sync::Arc;

use dukui_platform::files::{Written, write_whole_unless};
use serde::{Deserialize, Serialize};

use super::follow::Located;
use super::{FileError, FileErrorKind, FileRef, Seen, only_a_file, service, system};

/// Tells one state of a file from every other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    seen: Seen,
    /// What the members of a folder are, for a document that is one: a
    /// change within a member changes nothing of the folder's own.
    members: u64,
}

/// A stamp for another run of the app. What tells a file from another is
/// not in it: the disk may have another number after a restart, and a
/// program in a sandbox is given another for the file each time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KeptStamp {
    size: u64,
    changed: (i64, i64),
    /// In decimal digits, as they may not fit a stored file's integers.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    members: String,
}

impl Stamp {
    /// The stamp of the file, or of the folder, that `metadata` is of at
    /// `path`.
    fn of(path: &Path, metadata: &Metadata) -> io::Result<Stamp> {
        let seen = Seen::of(metadata);
        if !metadata.is_dir() {
            return Ok(Stamp { seen, members: 0 });
        }
        let mut hasher = DefaultHasher::new();
        hash_members(path, &mut hasher)?;
        // A folder's own size and time say less than its members, and change
        // with those that are not in their places yet.
        let seen = Seen { size: 0, changed: (0, 0), ..seen };
        Ok(Stamp { seen, members: hasher.finish() })
    }

    /// What the open `file` is, which is no folder.
    pub(crate) fn of_open(file: &File) -> io::Result<Stamp> {
        Ok(Stamp { seen: Seen::of(&file.metadata()?), members: 0 })
    }

    pub(crate) fn keep(self) -> KeptStamp {
        let Seen { size, changed, is_folder, .. } = self.seen;
        let members = if is_folder { self.members.to_string() } else { String::new() };
        KeptStamp { size, changed, members }
    }
}

/// What the names of a package's new members begin with until they are in
/// their places. They are no members yet, so a stamp does not count them.
pub(crate) const STAGED: &str = ".new-";

/// Puts the names in `folder`, and what each is, into `hasher`.
fn hash_members(folder: &Path, hasher: &mut DefaultHasher) -> io::Result<()> {
    let mut entries = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    let is_staged = |name: OsString| name.as_encoded_bytes().starts_with(STAGED.as_bytes());
    for entry in entries.into_iter().filter(|entry| !is_staged(entry.file_name())) {
        // Links are not followed, as none is a member.
        let metadata = entry.metadata()?;
        entry.file_name().hash(hasher);
        if metadata.is_dir() {
            hash_members(&entry.path(), hasher)?;
        } else {
            let Seen { size, changed, .. } = Seen::of(&metadata);
            (size, changed).hash(hasher);
        }
        // Where a folder ends is known by this.
        metadata.is_dir().hash(hasher);
    }
    Ok(())
}

/// Why a file was not written over.
#[derive(Debug)]
pub(crate) enum NotReplaced {
    /// Another program changed it, or put another file in its place.
    Changed,
    /// It is not there any more.
    Gone,
    Failed(FileError),
    /// It was written over, but it may not last through a power cut.
    Unsure(Stamp, FileError),
}

impl<E: Into<FileError>> From<E> for NotReplaced {
    fn from(error: E) -> NotReplaced {
        NotReplaced::Failed(error.into())
    }
}

impl FileRef {
    /// The file to read a document from, with what it is now. It reads the
    /// disk.
    pub(crate) fn open_stamped(&self) -> Result<(Arc<File>, Stamp), FileError> {
        let file = self.open_for_reading()?;
        let stamp = Stamp::of_open(&file)?;
        Ok((file, stamp))
    }

    /// What the file is now. It reads the disk.
    pub(crate) fn stamp(&self) -> Result<Stamp, FileError> {
        match self.locate()? {
            Located::Path(path, metadata) => Ok(Stamp::of(&path, &metadata)?),
            // It left its folder: a write would make another file.
            Located::Held(_) => Err(FileError::of(FileErrorKind::NotFound)),
        }
    }

    /// Writes the whole file anew, as [`FileRef::write_blocking`] does, with
    /// what `fill` puts in, unless it is another now than `as_it_was`, or
    /// gone; with none given, whatever is there is written over. It gives
    /// what the file is then.
    pub(crate) fn replace(
        &self,
        as_it_was: Option<Stamp>,
        fill: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> Result<Stamp, NotReplaced> {
        let path = match self.locate_for_change() {
            // It went. A new file takes the name it had only if that was
            // asked for, since it may be under another name now.
            Err(error) if error.kind() == FileErrorKind::NotFound && as_it_was.is_some() => {
                return Err(NotReplaced::Gone);
            }
            Err(error) if error.kind() == FileErrorKind::NotFound => self.current_path()?,
            found => found?,
        };
        only_a_file(&path)?;
        let mut is_gone = false;
        let written = write_whole_unless(&path, fill, |there| {
            let Some(before) = as_it_was else { return true };
            is_gone = there.is_none();
            there.is_some_and(|there| Seen::of(there) == before.seen)
        });
        let taken = |new: &Metadata| {
            self.take(&path, new);
            Stamp { seen: Seen::of(new), members: 0 }
        };
        match written.map_err(|error| self.refused(error))? {
            Written::Whole(new) => Ok(taken(&new)),
            Written::Unsure(new, error) => Err(NotReplaced::Unsure(taken(&new), error.into())),
            Written::Not if is_gone => Err(NotReplaced::Gone),
            Written::Not => Err(NotReplaced::Changed),
        }
    }

    /// Whether the file, which is no longer in its folder, is in the Trash,
    /// where that can be told: of one that is still open here, or that docd
    /// serves. It may wait for docd.
    pub(crate) fn is_in_trash(&self) -> bool {
        if let Some(service) = self.served_by() {
            let what = "whether a file is in the Trash is not known";
            let is_there = service.is_in_trash(&self.path());
            return service::or_said(what, is_there).unwrap_or_default();
        }
        let Some(handle) = self.handle() else { return false };
        let path = system::path_of(&handle);
        path.is_ok_and(|path| file_work::trash::is_in_one(&path.to_string_lossy()))
    }

    /// Whether there is a file now. It reads the disk.
    pub(crate) fn is_there(&self) -> bool {
        self.stamp().is_ok_and(|_| fs::metadata(self.path()).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{self, Seek, Write};

    use super::super::tests::Folder;
    use super::NotReplaced;
    use crate::FileRef;

    #[test]
    fn a_file_that_another_program_changed_is_not_written_over() {
        let folder = Folder::new();
        let path = folder.0.join("plan.md");
        fs::write(&path, "one").unwrap();
        let file = FileRef::chosen(path.clone());
        let (_, stamp) = file.open_stamped().unwrap();
        let next = file.replace(Some(stamp), |copy| copy.write_all(b"two")).unwrap();
        assert_ne!(next, stamp);
        assert_eq!(file.stamp().unwrap(), next, "the app's own write is no change");
        fs::write(&path, "theirs, longer").unwrap();
        let refused = file.replace(Some(next), |copy| copy.write_all(b"three"));
        assert!(matches!(refused, Err(NotReplaced::Changed)), "{refused:?}");
        assert_eq!(fs::read(&path).unwrap(), b"theirs, longer");
        file.replace(None, |copy| copy.write_all(b"mine")).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"mine");
        // What was put in can be read before it takes the file's place.
        let put_in = |copy: &mut fs::File| {
            copy.write_all(b"ours")?;
            copy.rewind()?;
            assert_eq!(io::read_to_string(copy)?, "ours");
            Ok(())
        };
        file.replace(None, put_in).unwrap();
    }

    #[test]
    fn a_file_that_went_is_written_again_only_if_that_is_asked_for() {
        let folder = Folder::new();
        let path = folder.0.join("plan.md");
        fs::write(&path, "one").unwrap();
        let file = FileRef::at(path.clone());
        let (_, stamp) = file.open_stamped().unwrap();
        assert!(file.is_there());
        fs::remove_file(&path).unwrap();
        assert!(!file.is_there());
        let gone = file.replace(Some(stamp), |copy| copy.write_all(b"again"));
        assert!(matches!(gone, Err(NotReplaced::Gone)), "{gone:?}");
        assert!(!path.exists(), "it may be under another name now");
        // One that goes while the new one is written is not made again either.
        file.replace(None, |copy| copy.write_all(b"again")).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"again");
        let stamp = file.stamp().unwrap();
        let gone = file.replace(Some(stamp), |copy| {
            fs::rename(&path, folder.0.join("moved.md"))?;
            copy.write_all(b"more")
        });
        assert!(matches!(gone, Err(NotReplaced::Gone)), "{gone:?}");
        assert!(!path.exists());
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1, "no copy stays");
    }

    #[test]
    fn a_folder_is_another_once_a_member_changed_in_its_place() {
        let folder = Folder::new();
        let book = folder.0.join("Trip.book");
        fs::create_dir_all(book.join("pages")).unwrap();
        let page = book.join("pages/1");
        fs::write(&page, "one").unwrap();
        let file = FileRef::at(book.clone());
        let stamp = file.stamp().unwrap();
        assert_eq!(file.stamp().unwrap(), stamp);
        fs::write(&page, "other").unwrap();
        let changed = file.stamp().unwrap();
        assert_ne!(changed, stamp);
        assert_ne!(changed.keep(), stamp.keep(), "and so after a restart");
        fs::rename(&page, book.join("1")).unwrap();
        assert_ne!(file.stamp().unwrap().keep(), changed.keep());
    }
}
