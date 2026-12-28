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
//! What a file cannot give is never written over: a damaged file, which one
//! of settings is only where more than single values of it do not read, is
//! renamed aside, and one of a newer version, or one that the system does
//! not let the app read or rename, is left alone for as long as the app
//! runs.
//!
//! A type that asks for it has a copy of its file as it was before the
//! day's first change, `NAME.yesterday.toml`, from which a file that is
//! damaged or gone comes back. The day is a key of the file's own, so that
//! neither a restored backup nor a clock that was wrong is taken for a
//! change.
//!
//! A file that is read once and written many times may have been written by
//! another program meanwhile. [`Disk::look`] tells by the file's identity,
//! size and time, which costs no reading, and [`merged`] puts the two
//! together.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use dukui_platform::files::{attribute, clear_left_behind, write_whole, write_whole_with};
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use toml::{Table, Value};

use super::decode::{self, Unread};
use super::encode::{Tree, Unknown};
use super::held;
use super::{Rest, StoredFile};
use crate::chain::{SavedMark, saved_marks};
use crate::file::Seen;
use crate::time::Date;
use crate::{FileError, FileErrorKind, log};

/// The attribute that holds a file's digest, in hexadecimal.
const DIGEST: &str = "user.dukui.digest";

/// The key of the file's table that holds the marks of clients and pages
/// on its value, which is no key of the value's.
const MARKS: &str = "dukui-marks";

/// The key of the file that says the day it was last written on, where the
/// type keeps the copy of the day before.
const DAY: &str = "dukui-day";

/// The largest file read of a type that gives no limit of its own: settings
/// are far smaller, and a file another program put there must not take the
/// app's memory.
pub(crate) const MOST: u64 = 64 << 20;

/// How many damaged files are kept of each before the last is replaced.
const ASIDE_MOST: usize = 9;

/// What a type asks of its file.
#[derive(Clone, Copy, Debug)]
struct Rules {
    /// The most bytes the file has.
    at_most: u64,
    /// Whether the file as it was before the day's first change is kept.
    yesterday: bool,
    /// What can be read of a file that does not read as a whole.
    rest: fn(Table) -> Option<Rest>,
}

/// A stored file, as its writes know it.
pub(crate) struct Disk {
    path: PathBuf,
    rules: Rules,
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
    /// The file as it was read or last written, by which a change by another
    /// program is told.
    seen: Option<Seen>,
    /// The value it held then, by the keys of its type; what the type starts
    /// with where there was no file.
    held: Table,
    /// The day it was last written on, for the copy of the day before.
    day: Option<String>,
    /// Why the file is left alone, if it is.
    left_alone: Option<FileError>,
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
    /// Whether the value is from the copy of the day before.
    pub(crate) yesterday: bool,
}

impl<T> Loaded<T> {
    pub(super) fn nothing() -> Loaded<T> {
        Loaded { value: None, foreign: false, marks: Vec::new(), set_aside: None, yesterday: false }
    }

    /// The same with `change` of the value.
    fn map<U>(self, change: impl FnOnce(T) -> U) -> Loaded<U> {
        let Loaded { value, foreign, marks, set_aside, yesterday } = self;
        Loaded { value: value.map(change), foreign, marks, set_aside, yesterday }
    }
}

/// What another program made of a file since the app read or wrote it.
#[derive(Debug, PartialEq)]
pub(crate) struct News {
    /// The value the file held before, by the keys of its type.
    pub(crate) before: Table,
    /// What it holds instead.
    pub(crate) loaded: Loaded<Table>,
    /// Whether the person made it, in the system's Settings.
    pub(crate) by_person: bool,
}

/// The bytes of a file, read as a `T`.
struct Content<T> {
    value: T,
    /// The value's keys as the file has them, with those the type does not
    /// know.
    table: Value,
    marks: Vec<SavedMark>,
    day: Option<String>,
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

/// The bytes of the file at `path`, which is refused by its length before
/// anything is read if it has more than `most`.
fn read_bytes(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    let metadata = file.metadata()?;
    // The length of what is no file, such as a folder, says nothing.
    if !metadata.is_file() || metadata.len() <= most {
        // It may have grown since its length was asked.
        file.take(most + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 <= most {
            return Ok(bytes);
        }
    }
    Err(io::ErrorKind::FileTooLarge.into())
}

/// The file at `path` as it is, or none that can be told.
fn seen(path: &Path) -> Option<Seen> {
    fs::metadata(path).ok().map(|metadata| Seen::of(&metadata))
}

/// `theirs`, the value another program wrote, with what `ours` changed since
/// both were `before`: the value of a key that both changed is ours, since
/// the person sees that one.
pub(crate) fn merged(before: &Table, ours: Table, mut theirs: Table) -> Table {
    theirs.retain(|key, _| ours.contains_key(key) || !before.contains_key(key));
    for (key, value) in ours {
        if before.get(&key) != Some(&value) {
            theirs.insert(key, value);
        }
    }
    theirs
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

/// Takes note that the file holds `content`.
fn holds<T>(
    last: &mut Last,
    content: Content<T>,
    digest: String,
    foreign: bool,
    encode: &impl Fn(&T) -> Tree,
) -> Loaded<T> {
    let Content { value, table, marks, day } = content;
    let tree = encode(&value);
    last.held = tree.clone().into_table().unwrap_or_default();
    last.unknown = Unknown::of(table, tree);
    last.digest = Some(digest);
    last.day = day;
    Loaded { value: Some(value), foreign, marks, ..Loaded::nothing() }
}

impl Disk {
    /// The file at `path`, one of DukUI's own.
    pub(crate) fn new(path: PathBuf) -> Disk {
        let rules = Rules { at_most: MOST, yesterday: false, rest: |_| None };
        Disk { path, rules, last: Mutex::default() }
    }

    /// The file of the type `T` in `folder`.
    pub(crate) fn of<T: StoredFile>(folder: &Path) -> Disk {
        let rules = Rules { at_most: T::AT_MOST, yesterday: T::YESTERDAY, rest: T::__rest };
        // Until there is a file the app has what the type starts with.
        let held = Tree::of(&T::default()).ok().and_then(Tree::into_table).unwrap_or_default();
        let last = Mutex::new(Last { held, ..Last::default() });
        Disk { rules, last, ..Disk::new(folder.join(format!("{}.toml", T::NAME))) }
    }

    /// Where the file is.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    fn name(&self) -> std::path::Display<'_> {
        self.path.display()
    }

    fn last(&self) -> MutexGuard<'_, Last> {
        self.last.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads the file as a `T`, or the copy of the day before where it is
    /// damaged or gone. `encode` gives a value's tree, by which the keys the
    /// type does not know are found.
    pub(crate) fn load<T: DeserializeOwned>(&self, encode: impl Fn(&T) -> Tree) -> Loaded<T> {
        clear_left_behind(&self.path);
        let mut last = self.last();
        let loaded = self.read(&mut last, &encode);
        if loaded.value.is_some() || last.left_alone.is_some() || !self.rules.yesterday {
            return loaded;
        }
        self.read_yesterday(&mut last, loaded, &encode)
    }

    /// Reads the file, and no copy, for a value that takes its place next.
    pub(crate) fn load_replaced<T: DeserializeOwned>(
        &self,
        encode: impl Fn(&T) -> Tree,
    ) -> Loaded<T> {
        self.read(&mut self.last(), &encode)
    }

    /// The value the file holds, for a program that may not write it: a file
    /// that is damaged gives none and stays where it is, for the program that
    /// may.
    pub(crate) fn peek<T: DeserializeOwned>(&self) -> Result<Option<T>, FileError> {
        let bytes = match read_bytes(&self.path, self.rules.at_most) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        match self.content(&bytes) {
            Ok(content) => Ok(Some(content.value)),
            Err(Unread::Newer) => Err(FileError::of(FileErrorKind::Newer)),
            Err(Unread::Damaged(why)) => {
                log::info(format_args!("{} could not be read: {why}", self.name()));
                Ok(None)
            }
        }
    }

    fn read<T: DeserializeOwned>(
        &self,
        last: &mut Last,
        encode: &impl Fn(&T) -> Tree,
    ) -> Loaded<T> {
        // Before it is read: a change that comes meanwhile is found by the
        // next look.
        last.seen = seen(&self.path);
        let bytes = match read_bytes(&self.path, self.rules.at_most) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Loaded::nothing(),
            Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
                return self.damaged(last, &error.to_string());
            }
            // The file may be a good one, so it is neither moved nor
            // replaced by the defaults the app runs on.
            Err(error) => {
                let why = error.to_string();
                return self.left_alone(last, error.into(), &why);
            }
        };
        match self.content(&bytes) {
            Ok(content) => {
                let digest = digest(&bytes);
                let foreign = is_foreign(&self.path, &digest);
                holds(last, content, digest, foreign, encode)
            }
            Err(Unread::Newer) => {
                let error = FileError::of(FileErrorKind::Newer);
                self.left_alone(last, error, &Unread::Newer)
            }
            Err(Unread::Damaged(why)) => self.damaged(last, &why),
        }
    }

    /// Reads the copy of the day before as the file that is `gone`, and puts
    /// it in its place.
    fn read_yesterday<T: DeserializeOwned>(
        &self,
        last: &mut Last,
        gone: Loaded<T>,
        encode: &impl Fn(&T) -> Tree,
    ) -> Loaded<T> {
        let copy = self.yesterday();
        let bytes = match read_bytes(&copy, self.rules.at_most) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return gone,
            Err(error) => {
                log::info(format_args!("{} could not be read either: {error}", copy.display()));
                return gone;
            }
        };
        let content = match self.content(&bytes) {
            Ok(content) => content,
            Err(why) => {
                log::info(format_args!("{} could not be read either: {why}", copy.display()));
                return gone;
            }
        };
        let digest = digest(&bytes);
        let foreign = is_foreign(&copy, &digest);
        let loaded = holds(last, content, digest, foreign, encode);
        log::info(format_args!("{} is as {} has it", self.name(), copy.display()));
        if let Err(error) = self.put(last, &bytes, foreign) {
            // The next start finds the copy, and the next write tries again.
            last.digest = None;
            log::info(format_args!("{} is still to be written: {error}", self.name()));
        }
        Loaded { set_aside: gone.set_aside, yesterday: true, ..loaded }
    }

    /// `bytes`, the whole of a file, read as a `T`.
    fn content<T: DeserializeOwned>(&self, bytes: &[u8]) -> Result<Content<T>, Unread> {
        let damaged = |why: &dyn std::fmt::Display| Unread::Damaged(why.to_string());
        let text = std::str::from_utf8(bytes).map_err(|error| damaged(&error))?;
        let mut table = text.parse::<Table>().map_err(|error| damaged(&error))?;
        let name = self.path.file_stem().unwrap_or_default().to_string_lossy();
        let marks = table.remove(MARKS).map_or_else(Vec::new, |marks| saved_marks(marks, &name));
        let day = table.remove(DAY).and_then(|day| day.as_str().map(str::to_owned));
        let (value, table) = self.value(table)?;
        Ok(Content { value, table, marks, day })
    }

    /// The value that `table` holds, and what of it the value was read from.
    fn value<T: DeserializeOwned>(&self, table: Table) -> Result<(T, Value), Unread> {
        let read = |table: Table| {
            let table = Value::Table(table);
            decode::read::<T>(table.clone()).map(|value| (value, table))
        };
        let unread = match read(table.clone()) {
            Err(unread @ Unread::Damaged(_)) => unread,
            read => return read,
        };
        let Some(Rest { fields, unread: without }) = (self.rules.rest)(table) else {
            return Err(unread);
        };
        let rest = read(fields).map_err(|why| if why == Unread::Newer { why } else { unread })?;
        for why in without {
            log::info(format_args!("{}: a setting is its default: {why}", self.name()));
        }
        Ok(rest)
    }

    /// Reads `text` as the file's content, and touches no file: a recording
    /// says what the file held then. One that is damaged is as one that was
    /// not there, for the app that was recorded renamed it aside.
    pub(crate) fn load_text<T: DeserializeOwned>(
        &self,
        text: &str,
        encode: impl Fn(&T) -> Tree,
    ) -> Loaded<T> {
        let mut last = self.last();
        match self.content::<T>(text.as_bytes()) {
            Ok(content) => {
                let loaded = holds(&mut last, content, String::new(), false, &encode);
                last.digest = None;
                loaded
            }
            Err(Unread::Newer) => {
                let error = FileError::of(FileErrorKind::Newer);
                self.left_alone(&mut last, error, &Unread::Newer)
            }
            Err(Unread::Damaged(_)) => Loaded::nothing(),
        }
    }

    /// Takes the file as it is now for what was last written, once the
    /// recording of the app that wrote it was played. Returns whether there
    /// is one.
    pub(crate) fn take_over(&self) -> bool {
        let mut last = self.last();
        last.seen = seen(&self.path);
        last.digest = match read_bytes(&self.path, self.rules.at_most) {
            Ok(bytes) => Some(digest(&bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return false,
            // As in `load`: it may be a good one, which nothing replaces.
            Err(error) => {
                let why = error.to_string();
                self.left_alone::<()>(&mut last, error.into(), &why);
                None
            }
        };
        true
    }

    /// Reads the file again if another program wrote it since it was read or
    /// last written here, and gives what became of it. A file that was
    /// removed is no news: the app's own value is written again.
    pub(crate) fn look<T: DeserializeOwned>(&self, encode: impl Fn(&T) -> Tree) -> Option<News> {
        let mut last = self.last();
        let now = seen(&self.path)?;
        if last.left_alone.is_some() || last.seen == Some(now) {
            return None;
        }
        let same = read_bytes(&self.path, self.rules.at_most)
            .is_ok_and(|bytes| last.digest.as_ref() == Some(&digest(&bytes)));
        if same {
            last.seen = Some(now);
            return None;
        }
        log::debug(format_args!("{} is read again: another program wrote it", self.name()));
        let before = std::mem::take(&mut last.held);
        let loaded = self.read(&mut last, &encode);
        let loaded = loaded.map(|_| last.held.clone());
        let by_person = !loaded.foreign
            && loaded.value.as_ref().is_some_and(|theirs| {
                let set = held::set_in_settings(&self.path);
                let mut keys = theirs.keys().chain(before.keys());
                keys.all(|key| before.get(key) == theirs.get(key) || set.contains(key))
            });
        Some(News { before, loaded, by_person })
    }

    /// The file as text, for a recording to have what the app began with.
    /// None for one that is not there, or that the app cannot read either.
    pub(crate) fn text(&self) -> Option<String> {
        String::from_utf8(read_bytes(&self.path, self.rules.at_most).ok()?).ok()
    }

    /// Leaves the file as it is for as long as the app runs, for `why`,
    /// which is `error` to the app.
    fn left_alone<T>(
        &self,
        last: &mut Last,
        error: FileError,
        why: &dyn std::fmt::Display,
    ) -> Loaded<T> {
        last.left_alone = Some(error);
        log::info(format_args!(
            "{} is left as it is, and nothing is saved to it: {why}",
            self.name()
        ));
        Loaded::nothing()
    }

    /// Renames the file aside, for the person or a bug report, or leaves it
    /// alone when it cannot be renamed.
    fn damaged<T>(&self, last: &mut Last, why: &str) -> Loaded<T> {
        last.digest = None;
        match set_aside(&self.path) {
            Ok(name) => {
                log::info(format_args!(
                    "{} could not be read and was renamed to {name}: {why}",
                    self.name()
                ));
                Loaded { set_aside: Some(name), ..Loaded::nothing() }
            }
            Err(error) => {
                log::info(format_args!(
                    "{} could not be read, and nothing is saved to it, since it could not be \
                     renamed either: {why}; {error}",
                    self.name()
                ));
                last.left_alone = Some(error.into());
                Loaded::nothing()
            }
        }
    }

    /// Why the file is left as it is, if it is.
    pub(crate) fn why_left_alone(&self) -> Option<FileError> {
        self.last().left_alone.clone()
    }

    /// Writes `tree` as the whole file on the day `today`, with `marks` and
    /// the keys of the old one that it does not know. A file that would not
    /// change is not written, nor one that is left alone.
    pub(crate) fn write(
        &self,
        mut tree: Tree,
        marks: &[SavedMark],
        today: Date,
    ) -> Result<(), FileError> {
        let mut last = self.last();
        if last.left_alone.is_some() {
            return Ok(());
        }
        let known = tree.clone();
        if let Some(unknown) = &last.unknown {
            tree.keep_unknown(unknown);
        }
        let (Some(mut table), Some(held)) = (tree.into_table(), known.clone().into_table()) else {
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
        let day = self.rules.yesterday.then(|| today.to_string());
        // A value that is as it was does not begin a day.
        let is_same = last.digest.is_some() && last.held == held;
        let kept_day = if is_same { last.day.clone() } else { day.clone() };
        if let Some(day) = &kept_day {
            table.insert(DAY.to_owned(), Value::String(day.clone()));
        }
        let text = toml::to_string_pretty(&table).map_err(refused)?;
        if last.digest.as_ref() == Some(&digest(text.as_bytes())) {
            return Ok(());
        }
        if text.len() as u64 > self.rules.at_most {
            log::info(format_args!(
                "{} is not written: it would have {} bytes, and its type takes {} at most",
                self.name(),
                text.len(),
                self.rules.at_most
            ));
            return Err(FileError::of(FileErrorKind::TooLarge));
        }
        if last.digest.is_some() && last.day != kept_day {
            self.keep_yesterday(&mut last)?;
        }
        self.put(&mut last, text.as_bytes(), false)?;
        table.remove(MARKS);
        table.remove(DAY);
        last.unknown = last.unknown.take().and_then(|_| Unknown::of(Value::Table(table), known));
        last.held = held;
        last.day = kept_day;
        Ok(())
    }

    /// Writes `bytes` as the whole file. A `foreign` one stays known as
    /// another program's.
    fn put(&self, last: &mut Last, bytes: &[u8], foreign: bool) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        // One that fails may leave the old content or the new.
        last.digest = None;
        write_marked(&self.path, bytes, foreign)?;
        last.digest = Some(digest(bytes));
        last.seen = seen(&self.path);
        Ok(())
    }

    /// The copy of the file as it was before the day's first change.
    fn yesterday(&self) -> PathBuf {
        let name = self.path.file_stem().unwrap_or_default().to_string_lossy();
        self.path.with_file_name(format!("{name}.yesterday.toml"))
    }

    /// Makes that copy, before the day's first change.
    fn keep_yesterday(&self, last: &mut Last) -> io::Result<()> {
        let bytes = match read_bytes(&self.path, self.rules.at_most) {
            Ok(bytes) => bytes,
            // Somebody took it away, and there is nothing to copy.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        // What the app did not read itself is no copy to go back to.
        if last.digest.as_ref() != Some(&digest(&bytes)) {
            return Ok(());
        }
        write_marked(&self.yesterday(), &bytes, is_foreign(&self.path, &digest(&bytes)))
    }
}

/// Writes `bytes` as the whole file at `path`, with the digest that makes it
/// the app's own unless it is `foreign`.
fn write_marked(path: &Path, bytes: &[u8], foreign: bool) -> io::Result<()> {
    if foreign {
        return write_whole(path, bytes);
    }
    write_whole_with(path, bytes, DIGEST, digest(bytes).as_bytes())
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
