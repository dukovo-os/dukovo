// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The versions of a file that differ, the moments of a folder, and what
//! became of something since.

use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use file_work::plan::Moment;
use sysapi::subvolume::INODE_BITS;

use crate::{Earlier, Snapshot};

/// The most bytes of a file that is read to tell whether two versions with
/// one size and one time are the same.
const COMPARED_MOST: u64 = 1 << 20;

/// A file as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// The newest snapshot that has it.
    pub snapshot: Snapshot,
    /// Where it is read there.
    pub path: PathBuf,
    /// Its size.
    pub size: u64,
    /// When it was changed last.
    pub modified: Moment,
}

/// A folder as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    /// The snapshot that shows it so.
    pub snapshot: Snapshot,
    /// Where it is read there.
    pub path: PathBuf,
}

/// What the snapshots have, newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Versions<T> {
    /// The versions.
    pub rows: Vec<T>,
    /// How many snapshots could not be read, which may have more.
    pub unread: usize,
}

/// What became of something since a snapshot was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Since {
    /// It is there as it was.
    Same,
    /// Something else is there: another content, or another kind of thing.
    Changed,
    /// Nothing of its name is there now.
    Gone,
}

impl Earlier {
    /// The versions of the file that differ from the one there now, and
    /// from each other: each one once, by the newest snapshot that has it.
    /// A folder of its name is no version of a file.
    #[must_use]
    pub fn versions(&self) -> Versions<Version> {
        let now = self.now();
        let mut known: Vec<(PathBuf, Metadata)> =
            fs::symlink_metadata(&now).ok().map(|there| (now, there)).into_iter().collect();
        let mut found = Versions { rows: Vec::new(), unread: 0 };
        for snapshot in self.snapshots() {
            let (path, there) = match self.at(snapshot) {
                Ok(Some(there)) => there,
                Ok(None) => continue,
                Err(_) => {
                    found.unread += 1;
                    continue;
                }
            };
            if there.is_dir() || known.iter().any(|(at, one)| is_same((at, one), (&path, &there))) {
                continue;
            }
            found.rows.push(Version {
                snapshot: snapshot.clone(),
                path: path.clone(),
                size: there.len(),
                modified: modified(&there),
            });
            known.push((path, there));
        }
        found
    }

    /// The moments at which the folder was there and can be looked at.
    #[must_use]
    pub fn folders(&self) -> Versions<Folder> {
        let mut found = Versions { rows: Vec::new(), unread: 0 };
        for snapshot in self.snapshots() {
            match self.at(snapshot) {
                Ok(Some((path, there))) if there.is_dir() => {
                    found.rows.push(Folder { snapshot: snapshot.clone(), path });
                }
                Ok(_) => {}
                Err(_) => found.unread += 1,
            }
        }
        found
    }
}

fn modified(there: &Metadata) -> Moment {
    Moment(there.mtime(), u32::try_from(there.mtime_nsec()).unwrap_or(0))
}

/// Whether the two files, neither a folder, hold the same.
///
/// Another size or time says that they do not. The same ones say that they
/// do for one file that the system has not seen changed since. For another
/// file, as a version that was put back is, or one whose rights changed,
/// what is in it decides if that is little: a program may set the time back
/// after it wrote. A larger one counts as another version, since one too
/// many does no harm.
fn is_same(a: (&Path, &Metadata), b: (&Path, &Metadata)) -> bool {
    let looks = |there: &Metadata| (there.file_type(), there.len(), modified(there));
    if looks(a.1) != looks(b.1) {
        return false;
    }
    let file = |there: &Metadata| (there.ino() & INODE_BITS, there.ctime(), there.ctime_nsec());
    if file(a.1) == file(b.1) {
        return true;
    }
    if a.1.is_symlink() {
        return matches!((fs::read_link(a.0), fs::read_link(b.0)), (Ok(a), Ok(b)) if a == b);
    }
    a.1.is_file() && a.1.len() <= COMPARED_MOST && hold_the_same(a.0, b.0).unwrap_or(false)
}

/// Whether the files `a` and `b`, of one size, have the same bytes.
fn hold_the_same(a: &Path, b: &Path) -> io::Result<bool> {
    let content = |path: &Path| {
        let mut content = Vec::new();
        File::open(path)?.take(COMPARED_MOST + 1).read_to_end(&mut content)?;
        io::Result::Ok(content)
    };
    Ok(content(a)? == content(b)?)
}

/// What became of `was`, something in a snapshot, whose place now is `now`.
/// A folder that is still a folder counts as the same: what is in it says
/// more by itself.
#[must_use]
pub fn since(was: &Metadata, now: &Path) -> Since {
    match fs::symlink_metadata(now) {
        Ok(now) if was.is_dir() && now.is_dir() => Since::Same,
        Ok(now) => {
            let looks = |there: &Metadata| (there.file_type(), there.len(), modified(there));
            if looks(was) == looks(&now) { Since::Same } else { Since::Changed }
        }
        Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Since::Gone
        }
        // Something is there that this person may not look at now.
        Err(_) => Since::Changed,
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::scratch::Scratch;

    /// The versions of `inner`, each by the time of its snapshot.
    fn versions(scratch: &Scratch, inner: &str) -> Vec<i64> {
        let found = scratch.earlier(inner).versions();
        assert_eq!(found.unread, 0);
        found.rows.iter().map(|version| version.snapshot.made).collect()
    }

    #[test]
    fn a_file_has_each_version_that_differs_once_by_its_newest_snapshot() {
        let mut scratch = Scratch::new("each");
        scratch.write("a/letter", "one", 10);
        scratch.snapshot(100);
        scratch.snapshot(200);
        scratch.write("a/letter", "two!", 210);
        scratch.snapshot(300);
        scratch.snapshot(400);
        scratch.write("a/letter", "three", 410);
        scratch.snapshot(500);
        // The present one is in the last snapshot, and is no earlier one.
        assert_eq!(versions(&scratch, "a/letter"), [400, 200]);
        let found = scratch.earlier("a/letter").versions();
        assert_eq!((found.rows[0].size, found.rows[0].modified), (4, Moment(210, 0)));
        assert_eq!(fs::read_to_string(&found.rows[1].path).unwrap(), "one");
        // Gone now, its last version is one too.
        fs::remove_file(scratch.now("a/letter")).unwrap();
        assert_eq!(versions(&scratch, "a/letter"), [500, 400, 200]);
    }

    #[test]
    fn a_version_that_was_put_back_is_the_present_one_and_not_an_earlier_one() {
        let mut scratch = Scratch::new("back");
        scratch.write("letter", "one", 10);
        scratch.snapshot(100);
        scratch.write("letter", "two", 110);
        scratch.snapshot(200);
        scratch.write("letter", "one", 10);
        assert_eq!(versions(&scratch, "letter"), [200]);
    }

    #[test]
    fn a_file_whose_time_was_set_back_after_a_change_is_told_apart() {
        let mut scratch = Scratch::new("vault");
        scratch.write("vault", "aaaa", 10);
        scratch.snapshot(100);
        scratch.write("vault", "bbbb", 10);
        assert_eq!(versions(&scratch, "vault"), [100]);
    }

    #[test]
    fn a_large_file_that_may_differ_is_shown() {
        let mut scratch = Scratch::new("large");
        let large = "x".repeat(COMPARED_MOST as usize + 1);
        scratch.write("disk", &large, 10);
        scratch.snapshot(100);
        assert_eq!(versions(&scratch, "disk"), [100]);
        scratch.write("disk", &large[1..], 10);
        scratch.snapshot(200);
        assert_eq!(versions(&scratch, "disk"), [100], "one that can be read is the present one");
    }

    #[test]
    fn a_link_is_told_by_where_it_leads_and_a_folder_is_no_version_of_a_file() {
        let mut scratch = Scratch::new("link");
        fs::create_dir(scratch.now("it")).unwrap();
        scratch.snapshot(100);
        fs::remove_dir(scratch.now("it")).unwrap();
        symlink("old", scratch.now("it")).unwrap();
        scratch.snapshot(200);
        fs::remove_file(scratch.now("it")).unwrap();
        symlink("new", scratch.now("it")).unwrap();
        assert_eq!(versions(&scratch, "it"), [200]);
        let folders = scratch.earlier("it").folders();
        assert_eq!(folders.rows.iter().map(|one| one.snapshot.made).collect::<Vec<_>>(), [100]);
    }

    #[test]
    fn a_folder_can_be_looked_at_in_each_snapshot_that_has_it() {
        let mut scratch = Scratch::new("folder");
        scratch.snapshot(100);
        scratch.write("papers/plan", "plan", 110);
        scratch.snapshot(200);
        scratch.snapshot(300);
        fs::remove_dir_all(scratch.now("papers")).unwrap();
        scratch.snapshot(400);
        let found = scratch.earlier("papers").folders();
        let made: Vec<i64> = found.rows.iter().map(|one| one.snapshot.made).collect();
        assert_eq!((made, found.unread), (vec![300, 200], 0));
        assert!(found.rows[0].path.join("plan").is_file());
        assert_eq!(scratch.earlier("").folders().rows.len(), 4, "the place itself always is");
    }

    #[test]
    fn what_became_of_something_is_told_by_its_name_kind_size_and_time() {
        let mut scratch = Scratch::new("since");
        for name in ["same", "changed", "gone", "folder/in"] {
            scratch.write(name, "text", 10);
        }
        let then = scratch.snapshot(100).folder.clone();
        scratch.write("changed", "text", 20);
        scratch.write("folder/more", "text", 20);
        fs::remove_file(scratch.now("gone")).unwrap();
        let of =
            |name: &str| since(&fs::symlink_metadata(then.join(name)).unwrap(), &scratch.now(name));
        assert_eq!(of("same"), Since::Same);
        assert_eq!(of("changed"), Since::Changed);
        assert_eq!(of("gone"), Since::Gone);
        assert_eq!(of("folder"), Since::Same);
        fs::remove_dir_all(scratch.now("folder")).unwrap();
        assert_eq!(of("folder/in"), Since::Gone);
        scratch.write("folder", "a file now", 30);
        assert_eq!(of("folder"), Since::Changed);
        assert_eq!(of("folder/in"), Since::Gone);
    }
}
