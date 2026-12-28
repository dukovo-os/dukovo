// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A document that is a folder of files: a [`Package`] to read, and a
//! [`PackageWriter`] that keeps the members that did not change and writes
//! the others.
//!
//! New members are written under hidden names in the folder itself, since an
//! app may have no right to what is around it. Once all of them are on the
//! disk they take their places one after the other, in the order they were
//! written, and the members that were neither written nor kept go. So a
//! power cut, or a disk that fails halfway, leaves each member whole, and
//! one that names the others, written last, names what is there.

use std::collections::{BTreeSet, VecDeque};
use std::fs::{self, File};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use dukui_platform::files::sync_folder;

use super::streams::DocumentReader;
use crate::file::{STAGED, within};
use crate::{FileError, FileErrorKind, RelativePath};

/// How many hidden names are tried for one member.
const TRIES: u32 = 100;

/// A document's folder to read.
#[derive(Debug)]
pub struct Package {
    folder: PathBuf,
}

impl Package {
    pub(super) fn at(folder: PathBuf) -> Package {
        Package { folder }
    }

    /// The names of its members, those in folders of it with the folder
    /// before them, in the order of their names.
    ///
    /// # Errors
    ///
    /// [`FileError`] when a folder cannot be listed.
    pub fn names(&self) -> Result<Vec<RelativePath>, FileError> {
        let mut names = Vec::new();
        members(&self.folder, "", &mut names)?;
        names.sort();
        Ok(names)
    }

    /// A member, whole.
    ///
    /// # Errors
    ///
    /// [`FileError`] when there is none of that name, and when it cannot be
    /// read.
    pub fn read(&self, name: &str) -> Result<Vec<u8>, FileError> {
        Ok(fs::read(place(&self.folder, name)?)?)
    }

    /// A member, to be read in parts.
    ///
    /// # Errors
    ///
    /// As [`Package::read`].
    pub fn open(&self, name: &str) -> Result<DocumentReader, FileError> {
        Ok(DocumentReader::new(File::open(place(&self.folder, name)?)?))
    }
}

/// Adds the files in `folder` to `names`, each with `before` in front.
fn members(folder: &Path, before: &str, names: &mut Vec<RelativePath>) -> Result<(), FileError> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        // A name that is not text is none that an app wrote.
        let Ok(name) = entry.file_name().into_string() else { continue };
        if name.starts_with(STAGED) {
            continue;
        }
        let (path, kind) = (format!("{before}{name}"), entry.file_type()?);
        if kind.is_dir() {
            members(&entry.path(), &format!("{path}/"), names)?;
        } else if kind.is_file() {
            names.push(RelativePath::new(path)?);
        }
    }
    Ok(())
}

/// Where the member `name` of `folder` is. A link in the folder leads
/// nowhere outside it.
fn place(folder: &Path, name: &str) -> Result<PathBuf, FileError> {
    let name = RelativePath::new(name)?;
    let mut path = folder.to_path_buf();
    for part in name.as_str().split('/') {
        path.push(part);
        if fs::symlink_metadata(&path).is_ok_and(|found| found.is_symlink()) {
            return Err(FileError::of(FileErrorKind::Denied));
        }
    }
    Ok(path)
}

/// Writes a document's folder. A member that is neither written nor kept is
/// gone once it is done.
#[derive(Debug)]
pub struct PackageWriter {
    folder: PathBuf,
    /// The members written, in order, each with where it waits.
    staged: VecDeque<(PathBuf, PathBuf)>,
    /// Every member there is to be.
    stays: BTreeSet<RelativePath>,
}

impl PackageWriter {
    /// Writes to `folder`, which is made if it is not there.
    pub(super) fn to(folder: PathBuf) -> Result<PackageWriter, FileError> {
        within::reaches(&folder)?;
        fs::create_dir_all(&folder)?;
        Ok(PackageWriter { folder, staged: VecDeque::new(), stays: BTreeSet::new() })
    }

    /// Writes the member `name`. Members take their places in the order
    /// they are written: write one that names the others last.
    ///
    /// # Errors
    ///
    /// [`FileError`] when it cannot be written, and when `name` is none.
    pub fn write(&mut self, name: &str, bytes: &[u8]) -> Result<(), FileError> {
        let place = place(&self.folder, name)?;
        let (mut file, waits) = self.stage()?;
        // Listed first, so that one that is cut short is taken away too.
        self.staged.push_back((waits, place));
        file.write_all(bytes)?;
        file.sync_all()?;
        self.stays.insert(RelativePath::new(name)?);
        Ok(())
    }

    /// A new file under a hidden name that nothing had: another program may
    /// have put a link where the next one would be.
    fn stage(&self) -> io::Result<(File, PathBuf)> {
        let random = RandomState::new();
        let mut tries = 0_u32;
        loop {
            let waits = self.folder.join(format!("{STAGED}{:016x}", random.hash_one(tries)));
            match File::options().write(true).create_new(true).open(&waits) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists && tries < TRIES => {
                    tries += 1;
                }
                made => return Ok((made?, waits)),
            }
        }
    }

    /// Keeps the member `name` as it is in the folder, and says whether
    /// there is one: a folder that is written for the first time, as by Save
    /// As, has none.
    ///
    /// # Errors
    ///
    /// [`FileError`] when `name` is no member's name.
    pub fn keep(&mut self, name: &str) -> Result<bool, FileError> {
        let is_there = place(&self.folder, name)?.is_file();
        if is_there {
            self.stays.insert(RelativePath::new(name)?);
        }
        Ok(is_there)
    }

    /// Puts what was written in its place, and takes the rest away.
    pub(super) fn finish(mut self) -> Result<(), FileError> {
        while let Some((waits, place)) = self.staged.front() {
            if let Some(folder) = place.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::rename(waits, place)?;
            // The others are taken away if the next fails.
            self.staged.pop_front();
        }
        self.sweep();
        for name in (Package { folder: self.folder.clone() }).names()? {
            if !self.stays.contains(&name) {
                fs::remove_file(place(&self.folder, name.as_str())?)?;
            }
        }
        sync_folder(&self.folder)?;
        Ok(())
    }

    /// Takes away what a save that was cut short left.
    fn sweep(&self) {
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        for entry in entries {
            if entry.file_name().as_encoded_bytes().starts_with(STAGED.as_bytes()) {
                // One that stays is a hidden file and no more.
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

impl Drop for PackageWriter {
    /// What a document that failed to write itself left.
    fn drop(&mut self) {
        for (waits, _) in &self.staged {
            // One that never was is gone already.
            let _ = fs::remove_file(waits);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{Package, PackageWriter};
    use crate::FileErrorKind;
    use crate::file::tests::Folder;

    fn names(package: &Package) -> Vec<String> {
        package.names().unwrap().iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_save_writes_what_changed_keeps_what_did_not_and_drops_the_rest() {
        let folder = Folder::new();
        let book = folder.0.join("Trip.book");
        let mut writer = PackageWriter::to(book.clone()).unwrap();
        for (name, words) in [("pictures/1.png", "one"), ("pictures/2.png", "two"), ("a", "1")] {
            writer.write(name, words.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
        let package = Package::at(book.clone());
        assert_eq!(names(&package), ["a", "pictures/1.png", "pictures/2.png"]);
        let written = fs::metadata(book.join("pictures/1.png")).unwrap().modified().unwrap();
        let mut writer = PackageWriter::to(book.clone()).unwrap();
        assert!(writer.keep("pictures/1.png").unwrap());
        assert!(!writer.keep("pictures/9.png").unwrap(), "there is none to keep");
        writer.write("a", b"2").unwrap();
        writer.finish().unwrap();
        assert_eq!(names(&package), ["a", "pictures/1.png"]);
        assert_eq!(package.read("a").unwrap(), b"2");
        let kept = fs::metadata(book.join("pictures/1.png")).unwrap().modified().unwrap();
        assert_eq!(kept, written);
    }

    #[test]
    fn a_save_that_is_given_up_leaves_the_folder_as_it_was() {
        let folder = Folder::new();
        let book = folder.0.join("Trip.book");
        fs::create_dir(&book).unwrap();
        fs::write(book.join("a"), "1").unwrap();
        let mut writer = PackageWriter::to(book.clone()).unwrap();
        writer.write("a", b"2").unwrap();
        writer.write("b", b"new").unwrap();
        assert_eq!(names(&Package::at(book.clone())), ["a"], "what waits is no member");
        drop(writer);
        assert_eq!(fs::read(book.join("a")).unwrap(), b"1");
        assert_eq!(fs::read_dir(&book).unwrap().count(), 1);
    }

    #[test]
    fn a_save_that_fails_halfway_leaves_no_strays_and_the_next_sweeps_what_a_crash_left() {
        let folder = Folder::new();
        let book = folder.0.join("Trip.book");
        fs::create_dir(&book).unwrap();
        fs::write(book.join(".new-0"), "of a crash").unwrap();
        let mut writer = PackageWriter::to(book.clone()).unwrap();
        writer.write("a", b"1").unwrap();
        writer.write("b/c", b"2").unwrap();
        writer.write("d", b"3").unwrap();
        // A folder cannot be made where a file is.
        fs::write(book.join("b"), "in the way").unwrap();
        writer.finish().unwrap_err();
        assert_eq!(fs::read(book.join("a")).unwrap(), b"1");
        let mut there: Vec<_> =
            fs::read_dir(&book).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        there.sort();
        assert_eq!(there, [".new-0", "a", "b"]);
        let mut writer = PackageWriter::to(book.clone()).unwrap();
        writer.write("a", b"4").unwrap();
        writer.finish().unwrap();
        assert_eq!(fs::read_dir(&book).unwrap().count(), 1);
    }

    #[test]
    fn no_name_leads_out_of_the_folder() {
        let folder = Folder::new();
        let book = folder.0.join("Trip.book");
        fs::create_dir(&book).unwrap();
        fs::write(folder.0.join("secret"), "no").unwrap();
        std::os::unix::fs::symlink("../secret", book.join("link")).unwrap();
        let package = Package::at(book.clone());
        for name in ["../secret", "/etc/passwd", "a/../../secret", "", "link"] {
            assert_eq!(package.read(name).unwrap_err().kind(), FileErrorKind::Denied, "{name}");
            let mut writer = PackageWriter::to(book.clone()).unwrap();
            assert_eq!(writer.write(name, b"x").unwrap_err().kind(), FileErrorKind::Denied);
        }
    }
}
