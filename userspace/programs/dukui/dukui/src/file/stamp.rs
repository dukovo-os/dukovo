// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a file was when a document was read from it or written to it, so
//! that a later write never goes over what another program put there
//! meanwhile (section 21.4 of the design).

use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::Arc;

use dukui_platform::files::{Written, write_whole_unless};
use serde::{Deserialize, Serialize};

use super::follow::Located;
use super::{FileError, FileErrorKind, FileRef, Identity, Seen, only_a_file, service, system};
use crate::recording::kept::{self, Own, Unkept};

/// Tells one state of a file from every other.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stamp {
    seen: Seen,
    /// What the members of a folder are, for a document that is one: a
    /// change within a member changes nothing of the folder's own.
    members: u64,
    /// Whether it is a recording's, which has no number of the disk: that
    /// may be another in each run, as in a [`KeptStamp`].
    is_recorded: bool,
}

impl PartialEq for Stamp {
    fn eq(&self, other: &Stamp) -> bool {
        let mut seen = self.seen;
        if self.is_recorded || other.is_recorded {
            seen.identity.device = other.seen.identity.device;
        }
        (seen, self.members) == (other.seen, other.members)
    }
}

impl Own for Stamp {
    fn keep(&self) -> Result<serde_json::Value, Unkept> {
        let Seen { identity: Identity { number, created, .. }, is_folder, size, changed } =
            self.seen;
        kept::record([
            ("number", number.keep()),
            ("created", created.keep()),
            ("is_folder", is_folder.keep()),
            ("size", size.keep()),
            ("changed", changed.keep()),
            ("members", self.members.keep()),
        ])
    }

    fn back(from: &serde_json::Value) -> Option<Stamp> {
        let identity = Identity {
            device: 0,
            number: Own::back(from.get("number")?)?,
            created: Own::back(from.get("created")?)?,
        };
        let seen = Seen {
            identity,
            is_folder: Own::back(from.get("is_folder")?)?,
            size: Own::back(from.get("size")?)?,
            changed: Own::back(from.get("changed")?)?,
        };
        Some(Stamp { seen, members: Own::back(from.get("members")?)?, is_recorded: true })
    }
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
    /// The stamp of what was `seen` at `path`.
    fn of(path: &Path, seen: Seen) -> io::Result<Stamp> {
        if !seen.is_folder {
            return Ok(Stamp::of_file(seen));
        }
        let mut hasher = DefaultHasher::new();
        hash_members(path, &mut hasher)?;
        // A folder's own size and time say less than its members, and change
        // with those that are not in their places yet.
        let seen = Seen { size: 0, changed: (0, 0), ..seen };
        Ok(Stamp { seen, members: hasher.finish(), is_recorded: false })
    }

    /// The stamp of a file, which is no folder, that was `seen`.
    fn of_file(seen: Seen) -> Stamp {
        Stamp { seen, members: 0, is_recorded: false }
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
        let (file, metadata) = self.open_and_look()?;
        Ok((file, self.stamp_of(&metadata)))
    }

    /// The stamp of the file, no folder, that `metadata` is of, by the path
    /// that the app has for it.
    pub(crate) fn stamp_of(&self, metadata: &Metadata) -> Stamp {
        Stamp::of_file(self.seen_as(metadata))
    }

    /// What `metadata` says of this file. docd numbers what it serves anew
    /// each time that it starts, so that the number of such a file says
    /// nothing.
    fn seen_as(&self, metadata: &Metadata) -> Seen {
        let seen = Seen::of(metadata);
        let is_served = self.served_by().is_some();
        if is_served { Seen { identity: Identity::default(), ..seen } } else { seen }
    }

    /// What the file is now. It reads the disk.
    pub(crate) fn stamp(&self) -> Result<Stamp, FileError> {
        match self.locate()? {
            Located::Path(path, metadata) => Ok(Stamp::of(&path, self.seen_as(&metadata))?),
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
        let (mut is_gone, mut is_late) = (false, false);
        let stands = |there: Option<&Metadata>| {
            let Some(before) = as_it_was else { return true };
            is_gone = there.is_none();
            there.is_some_and(|there| self.stamp_of(there) == before)
        };
        let rename = |made: &Path, path: &Path| {
            let Some(service) = self.served_by() else { return fs::rename(made, path) };
            let saved = service.save(made, path);
            // docd says so of a file that another program changed while the
            // new one was on its way to the file's drive.
            is_late = saved.as_ref().is_err_and(|e| e.kind() == ErrorKind::ResourceBusy);
            saved
        };
        let written = write_whole_unless(&path, fill, stands, rename);
        if is_late && written.is_err() {
            return Err(NotReplaced::Changed);
        }
        let taken = |new: &Metadata| {
            self.take(&path, new);
            self.stamp_of(new)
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
        path.is_ok_and(|path| file_work::trash::holds(&path.to_string_lossy()))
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
    use std::path::{Path, PathBuf};

    use super::super::DIRECT_FROM;
    use super::super::service::stand_in::{Fails, StandIn};
    use super::super::tests::Folder;
    use super::{NotReplaced, Stamp};
    use crate::FileRef;
    use crate::recording::kept::Own;

    /// The file at `path` as an app has it that the person opened it with.
    fn served(docd: &StandIn, path: &Path) -> FileRef {
        let ticket = docd.service.ticket(&[FileRef::at(path)], true).unwrap();
        docd.service.take(ticket, true).unwrap().remove(0)
    }

    /// Writes `bytes` over `file`, which was `stamp`.
    fn put(file: &FileRef, stamp: Option<Stamp>, bytes: &[u8]) -> Result<Stamp, NotReplaced> {
        file.replace(stamp, |copy| copy.write_all(bytes))
    }

    #[test]
    fn a_file_that_docd_serves_is_its_own_after_each_write_until_another_program_changes_it() {
        let docd = StandIn::new(true);
        let theirs = docd.file("plan.md", b"one");
        let file = served(&docd, &theirs);
        let (_, stamp) = file.open_stamped().unwrap();
        let next = put(&file, Some(stamp), b"two").unwrap();
        assert_eq!(file.stamp().unwrap(), next);
        let next = put(&file, Some(next), b"three").unwrap();
        assert_eq!(fs::read(&theirs).unwrap(), b"three");
        docd.write(&theirs, b"other");
        let refused = put(&file, Some(next), b"four");
        assert!(matches!(refused, Err(NotReplaced::Changed)), "{refused:?}");

        // One that is made as it is saved.
        let new = PathBuf::from(&theirs).with_file_name("new.md");
        let file = served(&docd, &docd.serves(&new));
        let first = put(&file, None, b"one").unwrap();
        assert_eq!(file.stamp().unwrap(), first);
        put(&file, Some(first), b"two").unwrap();
        assert_eq!(fs::read(&new).unwrap(), b"two");
    }

    #[test]
    fn a_large_file_that_docd_serves_is_known_by_the_path_that_the_app_has() {
        let docd = StandIn::new(true);
        let long = "The lake. ".repeat(usize::try_from(DIRECT_FROM).unwrap() / 8);
        let theirs = docd.file("plan.md", long.as_bytes());
        let file = served(&docd, &theirs);
        let (opened, stamp) = file.open_stamped().unwrap();
        assert_eq!(io::read_to_string(&*opened).unwrap(), long);
        assert_eq!(file.stamp().unwrap(), stamp);
        let next = put(&file, Some(stamp), format!("{long}!").as_bytes()).unwrap();
        // It is read by a descriptor of the new file from then on.
        let (opened, stamp) = file.open_stamped().unwrap();
        assert_eq!(stamp, next);
        assert!(io::read_to_string(&*opened).unwrap().ends_with('!'));
    }

    #[test]
    fn a_file_is_the_same_after_docd_started_again() {
        let docd = StandIn::new(true);
        let theirs = docd.file("plan.md", b"one");
        let file = served(&docd, &theirs);
        assert_eq!(file.read_blocking().unwrap(), b"one");
        let (_, stamp) = file.open_stamped().unwrap();
        docd.starts_again();
        assert_eq!(file.stamp().unwrap(), stamp);
        put(&file, Some(stamp), b"two").unwrap();
        assert_eq!(fs::read(&theirs).unwrap(), b"two");
    }

    #[test]
    fn a_save_that_docd_did_not_end_well_is_told_by_what_became_of_the_file() {
        let docd = StandIn::new(true);
        let theirs = docd.file("plan.md", b"one");
        let file = served(&docd, &theirs);
        let (_, stamp) = file.open_stamped().unwrap();
        docd.fails(Fails::Unsure);
        let unsure = put(&file, Some(stamp), b"two");
        let Err(NotReplaced::Unsure(stamp, _)) = unsure else { panic!("{unsure:?}") };
        assert_eq!(fs::read(&theirs).unwrap(), b"two");
        assert_eq!(file.stamp().unwrap(), stamp, "what is there is the app's own");
        for stamp in [Some(stamp), None] {
            docd.fails(Fails::Late(b"theirs"));
            let late = put(&file, stamp, b"three");
            assert!(matches!(late, Err(NotReplaced::Changed)), "{late:?}");
            assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
        }
    }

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
    fn a_stamp_of_a_recording_is_that_of_the_file_whatever_the_number_of_its_disk() {
        let folder = Folder::new();
        let path = folder.0.join("plan.md");
        fs::write(&path, "one").unwrap();
        let file = FileRef::at(path.clone());
        let stamp = file.stamp().unwrap();
        let mut other = stamp;
        other.seen.identity.device += 1;
        assert_ne!(other, stamp);
        let recorded = Stamp::back(&Own::keep(&other).unwrap()).unwrap();
        assert_eq!((recorded, stamp), (stamp, recorded));
        file.replace(Some(recorded), |copy| copy.write_all(b"two, and longer")).unwrap();
        assert_ne!(file.stamp().unwrap(), recorded);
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
