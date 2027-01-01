// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the boxes of one person are kept: `~/.local/state/actions/boxes`
//! has a folder for each, by its name, with
//!
//! - `box.json`, the box;
//! - `home`, the home folder that programs in the box have;
//! - `lock`, which a running box holds, so that nobody removes it meanwhile.
//!
//! No box sees this folder ([`super::HIDDEN`]).

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use sysapi::fs::Lock;

use super::{BOX_MOST, Boxed, name_ok};

/// The boxes' folder, below the home.
const FOLDER: &str = ".local/state/actions/boxes";

/// How many boxes are listed, which no person makes by hand.
const LISTED_MOST: usize = 1000;

/// The boxes of one person.
#[derive(Clone, Debug)]
pub struct Boxes {
    folder: PathBuf,
}

/// Holds a box as long as it runs.
#[derive(Debug)]
pub struct Held {
    /// The lock goes with the file.
    _lock: File,
}

impl Boxes {
    /// The boxes in the home `home`.
    #[must_use]
    pub fn of(home: &str) -> Boxes {
        Boxes { folder: Path::new(home).join(FOLDER) }
    }

    /// The home folder that programs in the box `name` have.
    #[must_use]
    pub fn home(&self, name: &str) -> PathBuf {
        self.folder.join(name).join("home")
    }

    /// The record of the box `name`.
    pub(super) fn file(&self, name: &str) -> PathBuf {
        self.folder.join(name).join("box.json")
    }

    /// The box `name`, or `None` if there is none.
    ///
    /// # Errors
    ///
    /// Why its record does not read.
    pub fn load(&self, name: &str) -> Result<Option<Boxed>, String> {
        name_ok(name)?;
        let path = self.file(name);
        let file = match File::open(&path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            opened => opened.map_err(|err| format!("{}: {err}", path.display()))?,
        };
        let mut json = Vec::new();
        file.take(BOX_MOST as u64 + 1)
            .read_to_end(&mut json)
            .map_err(|err| format!("{}: {err}", path.display()))?;
        let read = Boxed::read(&json).and_then(|read| {
            if read.name == name {
                Ok(read)
            } else {
                Err(format!("it is of the box {}", read.name))
            }
        });
        read.map(Some).map_err(|why| format!("{} is no box: {why}", path.display()))
    }

    /// Keeps `boxed`, in the place of one of the same name, and makes its
    /// home folder.
    ///
    /// # Errors
    ///
    /// Why it is not kept.
    pub fn keep(&self, boxed: &Boxed) -> Result<(), String> {
        boxed.check()?;
        let home = self.home(&boxed.name);
        let failed = |path: &Path, err: io::Error| format!("{}: {err}", path.display());
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&home)
            .map_err(|err| failed(&home, err))?;
        let path = self.file(&boxed.name);
        let beside = path.with_extension(format!("{}.new", std::process::id()));
        let mut json = boxed.json()?;
        json.push('\n');
        let written = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&beside)
            .and_then(|mut file| {
                file.write_all(json.as_bytes())?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&beside, &path));
        written.map_err(|err| {
            // What is told is why the box is not kept.
            let _ = fs::remove_file(&beside);
            failed(&path, err)
        })
    }

    /// The boxes by name, and why any of them does not read.
    #[must_use]
    pub fn list(&self) -> (Vec<Boxed>, Vec<String>) {
        let Ok(entries) = fs::read_dir(&self.folder) else { return (Vec::new(), Vec::new()) };
        let names = entries.filter_map(Result::ok);
        let mut names: Vec<String> = names
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name_ok(name).is_ok())
            .take(LISTED_MOST)
            .collect();
        names.sort();
        let (mut found, mut failed) = (Vec::new(), Vec::new());
        for name in names {
            match self.load(&name) {
                Ok(boxed) => found.extend(boxed),
                Err(why) => failed.push(why),
            }
        }
        (found, failed)
    }

    /// Holds the box `name`, which must be kept, against its removal.
    ///
    /// # Errors
    ///
    /// Why it cannot be held.
    pub fn hold(&self, name: &str) -> Result<Held, String> {
        self.lock(name, Lock::Shared).map_err(|err| match err.kind() {
            io::ErrorKind::WouldBlock => format!("the box {name} is being removed"),
            _ => format!("the box {name} cannot be held: {err}"),
        })
    }

    fn lock(&self, name: &str, how: Lock) -> io::Result<Held> {
        let path = self.folder.join(name).join("lock");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(path)?;
        sysapi::fs::lock(&file, how, false)?;
        Ok(Held { _lock: file })
    }

    /// Removes the box `name` with its home folder. The folders the person
    /// picked stay as they are.
    ///
    /// # Errors
    ///
    /// Why it stays.
    pub fn remove(&self, name: &str) -> Result<(), String> {
        name_ok(name)?;
        let folder = self.folder.join(name);
        if !folder.is_dir() {
            return Err(format!("there is no box {name}: actions box list has those there are"));
        }
        let _held = self.lock(name, Lock::Exclusive).map_err(|err| match err.kind() {
            io::ErrorKind::WouldBlock => {
                format!("the box {name} is running: end what runs in it first")
            }
            _ => format!("the box {name} cannot be held: {err}"),
        })?;
        // The record goes first, so that a removal that stops half way
        // leaves no box with half of its home.
        match fs::remove_file(self.file(name)) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => {
                return Err(format!("the box {name} cannot be removed: {err}"));
            }
            _ => {}
        }
        fs::remove_dir_all(&folder)
            .map_err(|err| format!("{} is left over: {err}", folder.display()))
    }
}
