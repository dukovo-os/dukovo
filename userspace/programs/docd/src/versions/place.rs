// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! On which drive the versions of a file are, and in which folder there. It
//! is the rule of the Trash: what is on the drive of the person's home has
//! them in the home, and each other drive has a folder of its own at its
//! top, which is the person's and closed to others.
//!
//! Unlike the Trash, the drive of another computer has one too, if it lets
//! the person make it. Where the top of a drive is closed to the person, but
//! a copy into the home takes no room, as from one part of the system's
//! drive to another, the versions are in the home.

use std::io;

use file_job::bins::is_theirs;
use file_job::files::{Files, Held, reach};
use file_job::system::System;
use file_job::why::{error, is_unsupported, why};
use file_work::plan::Person;
use file_work::said::Why;
use file_work::versions::{IN_HOME, on_drive};
use file_work::{is_in, join, split};
use sysapi::dir::Dir;

/// Where the versions of some files are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The folder with a folder for each document.
    pub store: String,
    /// The top of its drive; none for the one in the home, which has files
    /// by their whole paths.
    pub top: Option<String>,
    /// Whether another computer has the drive, so that others may be at
    /// work in the folder as well.
    pub remote: bool,
}

impl Place {
    /// How the file at `path` is called here: a drive can be attached
    /// elsewhere the next time. None if it is on another drive.
    #[must_use]
    pub fn name_of(&self, path: &str) -> Option<String> {
        let Some(top) = &self.top else { return Some(path.to_owned()) };
        let beneath = is_in(path, top).then(|| &path[top.trim_end_matches('/').len()..])?;
        Some(beneath.trim_start_matches('/').to_owned())
    }

    /// The path of the file that is called `name` here.
    #[must_use]
    pub fn path_of(&self, name: &str) -> String {
        match &self.top {
            Some(top) if !name.is_empty() => join(top, name),
            Some(top) => top.clone(),
            None => name.to_owned(),
        }
    }
}

/// Finds out where versions are.
pub trait Finds: Send + Sync {
    /// Where those of the files in the folder at `folder` are, whether or
    /// not there is anything yet; it is there if it was to be `made`.
    ///
    /// # Errors
    ///
    /// Why the drive has none.
    fn of(&self, folder: &str, made: bool) -> io::Result<Place>;

    /// All that are there, on the drives that are here.
    fn all(&self) -> Vec<Place>;

    /// The person's home.
    fn home(&self) -> String;

    /// Whether the drive at the top `top` is the one the folder at `folder`
    /// is on. Without a top it is that of the home, or one with which the
    /// home shares its store.
    ///
    /// # Errors
    ///
    /// What looking fails with.
    fn is_on(&self, folder: &str, top: Option<&str>) -> io::Result<bool>;
}

/// The drives of this computer, for a person.
#[derive(Clone, Debug)]
pub struct Drives {
    /// Whose files they are.
    pub person: Person,
}

fn number(folder: &Dir) -> io::Result<u64> {
    Ok(System.facts_of(Held::Folder(folder))?.seen.dev)
}

/// Whether `error`, met on the way to a store, says that there is none and
/// that none can be made.
fn has_none(error: &io::Error) -> bool {
    use Why::{Changed, Denied, Missing, Name, ReadOnly};
    matches!(why(error), Denied | ReadOnly | Changed | Missing | Name) || is_unsupported(error)
}

/// The folder `name` in `at`, made if there is none.
fn enter_or_make(at: &Dir, name: &str) -> io::Result<Dir> {
    match at.dir_at(name) {
        Err(why) if why.raw_os_error() == Some(libc::ENOENT) => {
            match at.make(name, 0o700) {
                // Another thread was faster.
                Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {}
                made => made?,
            }
            // It holds nothing that a power cut may take if its own name
            // is not on the disk.
            match at.sync() {
                Err(why) if !is_unsupported(&why) => return Err(why),
                _ => {}
            }
            at.dir_at(name)
        }
        entered => entered,
    }
}

impl Drives {
    fn in_home(&self) -> Place {
        let store = join(&self.person.home, IN_HOME);
        Place { store, top: None, remote: System.drive(&self.person.home).remote }
    }

    fn make_in_home(&self) -> io::Result<Place> {
        let mut at = reach(&System, &self.person.home)?;
        for part in IN_HOME.split('/') {
            at = enter_or_make(&at, part)?;
        }
        Ok(self.in_home())
    }

    /// The top of the drive with the number `dev`, which the folder at
    /// `folder` is on.
    fn top(folder: &str, dev: u64) -> io::Result<String> {
        let mut top = folder;
        while let Some((above, _)) = split(top) {
            // Past a folder that is closed to the person is no top that
            // they could have anything at.
            if number(&reach(&System, above)?)? != dev {
                break;
            }
            top = above;
        }
        Ok(top.to_owned())
    }

    /// The person's own folder at the top of the drive with the number
    /// `dev`; none if there is none and none was to be `made`.
    fn at_top(&self, folder: &str, dev: u64, made: bool) -> io::Result<Option<Place>> {
        let top = Drives::top(folder, dev)?;
        let name = on_drive(self.person.uid);
        let at = reach(&System, &top)?;
        let store = if made { enter_or_make(&at, &name) } else { at.dir_at(&name) };
        let store = match store {
            Err(why) if !made && why.raw_os_error() == Some(libc::ENOENT) => return Ok(None),
            store => store?,
        };
        let path = join(&top, &name);
        // Somebody else could have made one of that name to read what the
        // person writes, or attached a drive there.
        if number(&store)? != dev || !is_theirs(&System, &top, &path, self.person.uid)? {
            return Err(error(libc::EACCES));
        }
        let remote = System.drive(&top).remote;
        Ok(Some(Place { store: path, top: Some(top), remote }))
    }

    /// Whether the home and the folder at `folder` are parts of one drive
    /// that can share data.
    fn shares(&self, folder: &str) -> bool {
        let (home, theirs) = (System.drive(&self.person.home), System.drive(folder));
        home.clones && theirs.clones && home.source == theirs.source
    }
}

impl Finds for Drives {
    fn of(&self, folder: &str, made: bool) -> io::Result<Place> {
        let dev = number(&reach(&System, folder)?)?;
        let in_home = || if made { self.make_in_home() } else { Ok(self.in_home()) };
        if dev == number(&reach(&System, &self.person.home)?)? {
            return in_home();
        }
        match self.at_top(folder, dev, made) {
            Ok(Some(place)) => Ok(place),
            Ok(None) if self.shares(folder) => in_home(),
            Ok(None) => {
                let top = Drives::top(folder, dev)?;
                let store = join(&top, &on_drive(self.person.uid));
                let remote = System.drive(&top).remote;
                Ok(Place { store, top: Some(top), remote })
            }
            Err(why) if has_none(&why) && self.shares(folder) => in_home(),
            Err(why) => Err(why),
        }
    }

    fn all(&self) -> Vec<Place> {
        let name = on_drive(self.person.uid);
        let at = |top: String| {
            let store = join(&top, &name);
            let theirs = is_theirs(&System, &top, &store, self.person.uid).unwrap_or(false);
            theirs.then_some(Place { store, top: Some(top), remote: false })
        };
        let in_home = self.in_home();
        let in_home = reach(&System, &in_home.store).is_ok().then_some(in_home);
        in_home.into_iter().chain(System.tops().into_iter().filter_map(at)).collect()
    }

    fn home(&self) -> String {
        self.person.home.clone()
    }

    fn is_on(&self, folder: &str, top: Option<&str>) -> io::Result<bool> {
        let dev = number(&reach(&System, folder)?)?;
        if dev == number(&reach(&System, top.unwrap_or(&self.person.home))?)? {
            return Ok(true);
        }
        Ok(top.is_none() && self.shares(folder))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use file_work::plan::Person;

    use super::{Drives, Finds, Place};
    use crate::kept::tests::Folder;

    #[test]
    fn a_file_is_called_by_its_place_on_its_drive() {
        let stick = Place {
            store: "/volumes/STICK/.Versions-1000".into(),
            top: Some("/volumes/STICK".into()),
            remote: false,
        };
        assert_eq!(stick.name_of("/volumes/STICK/a/b.txt").as_deref(), Some("a/b.txt"));
        assert_eq!(stick.name_of("/volumes/STICK2/b.txt"), None);
        assert_eq!(stick.path_of("a/b.txt"), "/volumes/STICK/a/b.txt");
        let home = Place { store: "/users/dana/x".into(), top: None, remote: false };
        assert_eq!(home.name_of("/users/dana/b.txt").as_deref(), Some("/users/dana/b.txt"));
        assert_eq!(home.path_of("/users/dana/b.txt"), "/users/dana/b.txt");
        let root = Place { store: "/.Versions-1000".into(), top: Some("/".into()), ..stick };
        assert_eq!(root.name_of("/a/b").as_deref(), Some("a/b"));
        assert_eq!(root.path_of("a/b"), "/a/b");
    }

    #[test]
    fn what_is_on_the_drive_of_the_home_has_its_versions_there() {
        let home = Folder::new("versions-home");
        let path = home.0.canonicalize().unwrap().to_str().unwrap().to_owned();
        let drives = Drives { person: Person { uid: sysapi::process::uid(), home: path.clone() } };
        assert_eq!(drives.all(), []);
        let looked = drives.of(&path, false).unwrap();
        assert!(!home.0.join(".local").exists());
        let made = drives.of(&path, true).unwrap();
        assert_eq!((&made, drives.of(&path, true).unwrap()), (&looked, made.clone()));
        assert_eq!(made.store, format!("{path}/.local/share/versions"));
        let mode = fs::metadata(&made.store).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert!(drives.is_on(&path, None).unwrap());
        assert_eq!(drives.all()[0], made);
    }

    #[test]
    fn another_drive_has_them_at_its_top() {
        // A drive that is always there, and not that of the home.
        let top = "/dev/shm";
        let home = Folder::new("versions-other");
        let folder = format!("{top}/docd-versions-{}", std::process::id());
        if fs::create_dir(&folder).is_err() {
            return;
        }
        let uid = 4_000_000 + std::process::id();
        let path = home.0.canonicalize().unwrap().to_str().unwrap().to_owned();
        let drives = Drives { person: Person { uid, home: path } };
        let (looked, on) = (drives.of(&folder, false), drives.is_on(&folder, None));
        let _ = fs::remove_dir(&folder);
        let place = looked.unwrap();
        assert_eq!(place.store, format!("{top}/.Versions-{uid}"));
        assert_eq!(place.top.as_deref(), Some(top));
        assert!(!on.unwrap());
        assert!(!std::path::Path::new(&place.store).exists());
    }
}
