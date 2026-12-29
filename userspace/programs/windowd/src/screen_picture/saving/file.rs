// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The file of a picture: its folder, its name, and whether it is still the
//! one that was written.

use std::ffi::OsStr;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use sysapi::time::{self, Civil};

/// How many pictures of one second get a name of their own. A person who
/// presses the key takes a few.
const SAME_SECOND_MOST: u32 = 99;

/// What a picture's name begins with while it is written: a dot, so that no
/// list of pictures shows it.
const PART: &str = ".picture";

/// A picture's file as it was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    path: PathBuf,
    /// Its file system and its number there, and how many bytes it has.
    is: (u64, u64, u64),
}

/// The folder that the setting `folder` names, for the person whose home is
/// `home`.
pub fn folder_of(folder: &str, home: &Path) -> PathBuf {
    folder.strip_prefix("~/").map_or_else(|| PathBuf::from(folder), |below| home.join(below))
}

/// The name of the `number`th picture of the second `at`:
/// `2026-12-23 21.41.07.png`, and `2026-12-23 21.41.07 2.png` for the next.
fn name(at: &Civil, number: u32) -> String {
    let Civil { year, month, day, hour, minute, second, .. } = at;
    let number = if number > 1 { format!(" {number}") } else { String::new() };
    format!("{year:04}-{month:02}-{day:02} {hour:02}.{minute:02}.{second:02}{number}.png")
}

/// Fails unless every folder on the way to `folder` that is there already
/// is a folder of root's which root alone changes: a link in another
/// account's folder would have root write wherever that account says.
fn is_roots(folder: &Path) -> io::Result<()> {
    if !folder.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut on_the_way: Vec<&Path> = folder.ancestors().collect();
    on_the_way.reverse();
    for folder in on_the_way {
        let found = match fs::symlink_metadata(folder) {
            // Nor is anything below it, and root makes the rest.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            found => found?,
        };
        if !found.is_dir() || found.uid() != 0 || found.mode() & 0o022 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}

/// The file that [`write()`] makes for a picture of the time `seconds` in
/// `folder`, if no other takes its name before.
pub fn free(folder: &Path, seconds: i64) -> PathBuf {
    let Ok(at) = time::local(seconds) else { return folder.to_owned() };
    let mut paths = (1..=SAME_SECOND_MOST).map(|number| folder.join(name(&at, number)));
    let free = paths.find(|path| fs::symlink_metadata(path).is_err());
    free.unwrap_or_else(|| folder.to_owned())
}

/// Writes `bytes` as the picture of the time `seconds`, in seconds since
/// 1970, into `folder`, which is made if it is missing. The file and the
/// folder are the person's alone. It is written with another name and moved
/// into place, so that nobody finds half a picture. `as_root` is whether
/// windowd is root's.
///
/// # Errors
///
/// What the file system fails with, [`io::ErrorKind::NotFound`] for a folder
/// that is not there and is not the person's to make, and
/// [`io::ErrorKind::PermissionDenied`] for root in a folder that is not
/// root's alone.
pub fn write(folder: &Path, seconds: i64, bytes: &[u8], as_root: bool) -> io::Result<Written> {
    if as_root {
        is_roots(folder)?;
    }
    let made = DirBuilder::new().recursive(true).mode(0o700).create(folder);
    made.map_err(|why| not_made(folder, why))?;
    let at = time::local(seconds)?;
    let part = folder.join(format!("{PART}-{}", std::process::id()));
    // One left behind by a window server that ended in the middle.
    match fs::remove_file(&part) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let written = fill(&part, bytes).and_then(|()| moved(&part, folder, &at));
    if written.is_err() {
        // What failed is what the person is told, whether or not the rest
        // can be tidied away.
        let _ = fs::remove_file(&part);
    }
    written
}

/// Why `folder` could not be made, which failed with `why`. One on a drive that
/// was taken out is made beside the other drives, where root alone makes any:
/// that it is not there says more than that it is not the person's.
fn not_made(folder: &Path, why: io::Error) -> io::Error {
    let is_there = fs::symlink_metadata(folder).is_ok();
    if why.kind() == io::ErrorKind::PermissionDenied && !is_there {
        return io::ErrorKind::NotFound.into();
    }
    why
}

/// Writes `bytes` into a new file at `part`.
fn fill(part: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(part)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Moves the file at `part` to the first name of the second `at` that no
/// file in `folder` has.
fn moved(part: &Path, folder: &Path, at: &Civil) -> io::Result<Written> {
    for number in 1..=SAME_SECOND_MOST {
        let path = folder.join(name(at, number));
        // A second name never takes the place of another file, as a move
        // would.
        match fs::hard_link(part, &path) {
            Ok(()) => fs::remove_file(part)?,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            // A file system without second names, as on a stick.
            Err(_) if fs::symlink_metadata(&path).is_ok() => continue,
            Err(_) => fs::rename(part, &path)?,
        }
        let is = identity(&fs::symlink_metadata(&path)?);
        return Ok(Written { path, is });
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// What tells a file from another at the same place.
fn identity(found: &fs::Metadata) -> (u64, u64, u64) {
    (found.dev(), found.ino(), found.len())
}

impl Written {
    /// Where the file is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The file's name.
    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or(OsStr::new("")).to_string_lossy().into_owned()
    }

    /// Fails unless `found` is the file that was written.
    fn is_still(&self, found: &fs::Metadata) -> io::Result<()> {
        if found.is_file() && identity(found) == self.is {
            Ok(())
        } else {
            Err(io::Error::other("another file has taken the picture's place"))
        }
    }

    /// The file's bytes, if it is still the one that was written.
    ///
    /// # Errors
    ///
    /// When it is another or gone, and what reading it fails with.
    pub fn read(&self) -> io::Result<Vec<u8>> {
        self.is_still(&fs::symlink_metadata(&self.path)?)?;
        let file = File::open(&self.path)?;
        self.is_still(&file.metadata()?)?;
        let mut bytes = Vec::new();
        // It has as many bytes as were written, and no more are read of
        // one that grows meanwhile.
        file.take(self.is.2).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// Deletes the file, if it is still the one that was written.
    ///
    /// # Errors
    ///
    /// When it is another or gone, and what deleting it fails with.
    pub fn delete(&self) -> io::Result<()> {
        self.is_still(&fs::symlink_metadata(&self.path)?)?;
        fs::remove_file(&self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 21:41:07 UTC on December 23, 2026.
    const AT: i64 = 1_798_062_067;

    fn empty(test: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("windowd-{test}-{}", std::process::id()));
        // A run before may have left one of the same number.
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir(&folder).unwrap();
        folder
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let mut names: Vec<String> =
            entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn of_a_folder_on_a_drive_that_was_taken_out_it_is_said_that_it_is_gone() {
        let folder = empty("gone");
        let refused = || io::Error::from(io::ErrorKind::PermissionDenied);
        assert_eq!(not_made(&folder.join("stick"), refused()).kind(), io::ErrorKind::NotFound);
        assert_eq!(not_made(&folder, refused()).kind(), io::ErrorKind::PermissionDenied);
        let full = not_made(&folder.join("stick"), io::ErrorKind::StorageFull.into());
        assert_eq!(full.kind(), io::ErrorKind::StorageFull);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_picture_has_the_name_of_its_second_and_the_next_of_that_second_a_number() {
        let civil = time::utc(AT).unwrap();
        assert_eq!(name(&civil, 1), "2026-12-23 21.41.07.png");
        assert_eq!(name(&civil, 2), "2026-12-23 21.41.07 2.png");
    }

    #[test]
    fn a_missing_folder_is_made_for_the_person_alone_and_no_picture_takes_another_s_place() {
        let home = empty("saves");
        let folder = folder_of("~/pictures/screenshots", &home);
        assert_eq!(folder, home.join("pictures/screenshots"));
        let write = |bytes: &[u8]| write(&folder, AT, bytes, false).unwrap();
        let (first, second) = (write(b"one"), write(b"two"));
        // Nothing else is left there. A space comes before a full stop.
        assert_eq!(names(&folder), [second.name(), first.name()]);
        assert_eq!(first.read().unwrap(), b"one");
        assert_eq!(second.read().unwrap(), b"two");
        assert_eq!(fs::metadata(&folder).unwrap().mode() & 0o777, 0o700);
        let mode = fs::metadata(folder.join(second.name())).unwrap().mode();
        assert_eq!(mode & 0o777, 0o600);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn root_saves_into_no_folder_that_another_account_could_have_linked() {
        let home = empty("roots");
        // What is below a folder that everyone may write in, as the
        // temporary folder is, is never root's alone.
        std::os::unix::fs::symlink("/", home.join("pictures")).unwrap();
        for folder in [home.join("pictures/screenshots"), home.join("new")] {
            let refused = write(&folder, AT, b"picture", true).unwrap_err();
            assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        }
        assert!(is_roots(Path::new("pictures")).is_err());
        assert_eq!(names(&home), ["pictures"]);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn only_the_file_that_was_written_is_read_and_deleted() {
        let folder = empty("deletes");
        let write = || write(&folder, AT, b"picture", false).unwrap();
        let written = write();
        let path = folder.join(written.name());
        // Another file of the same name and size, and a link to one.
        fs::write(folder.join("other"), b"another").unwrap();
        fs::rename(folder.join("other"), &path).unwrap();
        assert!(written.read().is_err() && written.delete().is_err());
        fs::rename(&path, folder.join("other")).unwrap();
        std::os::unix::fs::symlink(folder.join("other"), &path).unwrap();
        assert!(written.read().is_err() && written.delete().is_err());
        assert_eq!(names(&folder), [written.name(), "other".to_owned()]);
        fs::remove_file(&path).unwrap();
        let written = write();
        written.delete().unwrap();
        assert_eq!(names(&folder), ["other"]);
        fs::remove_dir_all(folder).unwrap();
    }
}
