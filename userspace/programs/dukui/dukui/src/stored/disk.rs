// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One stored file on the disk (section 21.1 of the design): read once,
//! when the app starts, and written whole, off the UI thread.
//!
//! Each file DukUI writes carries a digest of its bytes in an extended
//! attribute, set before the file is in place. A file whose bytes do not
//! match, or that has none, was written by another program, whose content
//! is held to the marks' rules (`Runtime::add_stored_model`). A program
//! that means to can write the attribute too: what keeps other programs
//! from the app's folder is the system's, and this only tells. The marks
//! that clients and web pages left on the value (section 8.4) are a table
//! of the file's own beside the value's keys.
//!
//! What a file cannot give is never written over: a damaged file is
//! renamed aside, and one of a newer version, or one that the system does
//! not let the app read or rename, is left alone for as long as the app
//! runs.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use dukui_platform::files::{attribute, write_whole_with};
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use toml::{Table, Value};

use super::decode::{self, Unread};
use super::encode::{Tree, Unknown};
use crate::chain::{SavedMark, saved_marks};
use crate::{FileError, FileErrorKind, log};

/// The attribute that holds a file's digest, in hexadecimal.
const DIGEST: &str = "user.dukui.digest";

/// The key of the file's table that holds the marks of clients and pages
/// on its value, which is no key of the value's.
const MARKS: &str = "dukui-marks";

/// The largest file read: settings are far smaller, and a file another
/// program put there must not take the app's memory.
const MOST: u64 = 64 << 20;

/// How many damaged files are kept of each before the last is replaced.
const ASIDE_MOST: usize = 9;

/// A stored file, as its writes know it.
pub(crate) struct Disk {
    path: PathBuf,
    /// One write at a time, each knowing what the last left.
    last: Mutex<Last>,
}

#[derive(Default)]
struct Last {
    /// What the file, as it was read or last written, has under keys that
    /// the app's types do not know.
    unknown: Option<Unknown>,
    /// The digest of what the file holds, or none where a write that failed
    /// may have left the old content or the new.
    digest: Option<String>,
    /// Whether the file is left alone.
    left_alone: bool,
}

/// What reading a file gave.
#[derive(Debug, PartialEq)]
pub(crate) struct Loaded<T> {
    /// The value, or none when there is none that the app can use.
    pub(crate) value: Option<T>,
    /// Whether another program wrote it.
    pub(crate) foreign: bool,
    /// The marks of clients and pages on the value.
    pub(crate) marks: Vec<SavedMark>,
    /// The name of the file a damaged one was renamed to.
    pub(crate) set_aside: Option<String>,
}

impl<T> Loaded<T> {
    pub(super) fn nothing() -> Loaded<T> {
        Loaded { value: None, foreign: false, marks: Vec::new(), set_aside: None }
    }
}

/// The SHA-256 of `bytes`, in hexadecimal digits.
pub(crate) fn digest(bytes: &[u8]) -> String {
    let mut text = String::new();
    for byte in Sha256::digest(bytes) {
        // Writing to a string does not fail.
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn read_bytes(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(MOST + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MOST {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

/// Whether the file at `path`, which holds bytes of the digest `ours`, was
/// written by another program.
fn is_foreign(path: &Path, ours: &str) -> bool {
    match attribute(path, DIGEST) {
        Ok(Some(written)) => written != ours.as_bytes(),
        Ok(None) => true,
        // Nothing can be told on a filesystem that keeps no attributes.
        Err(_) => false,
    }
}

impl Disk {
    pub(crate) fn new(path: PathBuf) -> Disk {
        Disk { path, last: Mutex::default() }
    }

    /// Where the file is.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    fn name(&self) -> std::path::Display<'_> {
        self.path.display()
    }

    /// Reads the file as a `T`. `encode` gives a value's tree, by which the
    /// keys the type does not know are found.
    pub(crate) fn load<T: DeserializeOwned>(&self, encode: impl FnOnce(&T) -> Tree) -> Loaded<T> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes = match read_bytes(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Loaded::nothing(),
            Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
                return self.damaged(&mut last, &error.to_string());
            }
            // The file may be a good one, so it is neither moved nor
            // replaced by the defaults the app runs on.
            Err(error) => return self.left_alone(&mut last, &error),
        };
        let table = match std::str::from_utf8(&bytes) {
            Ok(text) => text.parse::<Table>().map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        let mut table = match table {
            Ok(table) => table,
            Err(why) => return self.damaged(&mut last, &why),
        };
        let marks = self.take_marks(&mut table);
        let old = Value::Table(table);
        match decode::read::<T>(old.clone()) {
            Ok(value) => {
                let digest = digest(&bytes);
                let foreign = is_foreign(&self.path, &digest);
                last.unknown = Unknown::of(old, encode(&value));
                last.digest = Some(digest);
                Loaded { value: Some(value), foreign, marks, set_aside: None }
            }
            Err(Unread::Newer) => self.left_alone(&mut last, &Unread::Newer),
            Err(Unread::Damaged(why)) => self.damaged(&mut last, &why),
        }
    }

    /// Reads `text` as the file's content, and touches no file: a recording
    /// says what the file held then. One that is damaged is as one that was
    /// not there, for the app that was recorded renamed it aside.
    pub(crate) fn load_text<T: DeserializeOwned>(
        &self,
        text: &str,
        encode: impl FnOnce(&T) -> Tree,
    ) -> Loaded<T> {
        let Ok(mut table) = text.parse::<Table>() else { return Loaded::nothing() };
        let marks = self.take_marks(&mut table);
        let old = Value::Table(table);
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        match decode::read::<T>(old.clone()) {
            Ok(value) => {
                last.unknown = Unknown::of(old, encode(&value));
                Loaded { value: Some(value), foreign: false, marks, set_aside: None }
            }
            Err(Unread::Newer) => self.left_alone(&mut last, &Unread::Newer),
            Err(Unread::Damaged(_)) => Loaded::nothing(),
        }
    }

    /// Takes the file as it is now for what was last written, once the
    /// recording of the app that wrote it was played. Returns whether there
    /// is one.
    pub(crate) fn take_over(&self) -> bool {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        last.digest = match read_bytes(&self.path) {
            Ok(bytes) => Some(digest(&bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return false,
            // As in `load`: it may be a good one, which nothing replaces.
            Err(error) => {
                self.left_alone::<()>(&mut last, &error);
                None
            }
        };
        true
    }

    /// The file as text, for a recording to have what the app began with.
    /// None for one that is not there, or that the app cannot read either.
    pub(crate) fn text(&self) -> Option<String> {
        String::from_utf8(read_bytes(&self.path).ok()?).ok()
    }

    /// The marks in `table`, which holds them no more.
    fn take_marks(&self, table: &mut Table) -> Vec<SavedMark> {
        let name = self.path.file_stem().unwrap_or_default().to_string_lossy();
        table.remove(MARKS).map_or_else(Vec::new, |marks| saved_marks(marks, &name))
    }

    /// Leaves the file as it is for as long as the app runs.
    fn left_alone<T>(&self, last: &mut Last, why: &dyn std::fmt::Display) -> Loaded<T> {
        last.left_alone = true;
        log::info(format_args!(
            "{} is left as it is, and nothing is saved to it: {why}",
            self.name()
        ));
        Loaded::nothing()
    }

    /// Renames the file aside, for the person or a bug report, or leaves it
    /// alone when it cannot be renamed.
    fn damaged<T>(&self, last: &mut Last, why: &str) -> Loaded<T> {
        match set_aside(&self.path) {
            Ok(name) => {
                log::info(format_args!(
                    "{} could not be read and was renamed to {name}: {why}",
                    self.name()
                ));
                Loaded { set_aside: Some(name), ..Loaded::nothing() }
            }
            Err(error) => {
                last.left_alone = true;
                log::info(format_args!(
                    "{} could not be read, and nothing is saved to it, since it could not be \
                     renamed either: {why}; {error}",
                    self.name()
                ));
                Loaded::nothing()
            }
        }
    }

    /// Whether the file is left as it is.
    pub(crate) fn is_left_alone(&self) -> bool {
        self.last.lock().unwrap_or_else(PoisonError::into_inner).left_alone
    }

    /// Writes `tree` as the whole file, with `marks` and the keys of the
    /// old one that it does not know. A file that would not change is not
    /// written.
    pub(crate) fn write(&self, mut tree: Tree, marks: &[SavedMark]) -> Result<(), FileError> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if last.left_alone {
            return Ok(());
        }
        let known = last.unknown.as_ref().map(|unknown| {
            let known = tree.clone();
            tree.keep_unknown(unknown);
            known
        });
        let Some(mut table) = tree.into_table() else {
            log::info(format_args!("{} is not written: its value is no table", self.name()));
            return Err(FileError::of(FileErrorKind::Other));
        };
        let refused = |error: toml::ser::Error| {
            log::info(format_args!("{} is not written: {error}", self.name()));
            FileError::of(FileErrorKind::Other)
        };
        if !marks.is_empty() {
            table.insert(MARKS.to_owned(), Value::try_from(marks).map_err(refused)?);
        }
        let text = toml::to_string_pretty(&table).map_err(refused)?;
        let digest = digest(text.as_bytes());
        if last.digest.as_ref() == Some(&digest) {
            return Ok(());
        }
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        last.digest = None;
        write_whole_with(&self.path, text.as_bytes(), DIGEST, digest.as_bytes())?;
        last.digest = Some(digest);
        table.remove(MARKS);
        last.unknown = known.and_then(|known| Unknown::of(Value::Table(table), known));
        Ok(())
    }
}

/// Renames the file at `path` to a name beside it that says it is damaged,
/// and returns the name.
fn set_aside(path: &Path) -> io::Result<String> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut name = String::new();
    for number in 1..=ASIDE_MOST {
        name = match number {
            1 => format!("{stem}.damaged.toml"),
            _ => format!("{stem}.damaged-{number}.toml"),
        };
        if fs::symlink_metadata(path.with_file_name(&name)).is_err() {
            break;
        }
    }
    fs::rename(path, path.with_file_name(&name))?;
    Ok(name)
}
