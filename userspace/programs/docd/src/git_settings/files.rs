// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of git's settings, and what they say together: each includes
//! others, always or where a condition of `includeIf` holds.
//!
//! Any program of the person's can write such a file, so what one costs is
//! bounded: its bytes, those of all files, how many are included and how deep.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use file_work::git_settings::VALUE_MAX;

use super::Unreadable;
use super::format::{Value, parse};

/// The most bytes of one file.
const FILE_MAX: u64 = 1 << 20;

/// The most bytes of all files together, and of those that are gone through
/// at a time, where a file counts as often as it is included.
const ALL_MAX: usize = 4 << 20;

/// How deep one file includes another, as git has it.
const DEPTH_MAX: usize = 10;

/// The most files that are included, each as often as it is, and one that is
/// not there too.
const INCLUDED_MAX: usize = 64;

/// A setting that an app is told. The value of any other is dropped as it is
/// read.
#[derive(Clone, Copy)]
pub enum Setting {
    Name,
    Email,
    SigningKey,
    SigningFormat,
    SignsCommits,
    DefaultBranch,
}

impl Setting {
    pub(super) fn of(key: &[u8]) -> Option<Setting> {
        Some(match key {
            b"user.name" => Setting::Name,
            b"user.email" => Setting::Email,
            b"user.signingkey" => Setting::SigningKey,
            b"gpg.format" => Setting::SigningFormat,
            b"commit.gpgsign" => Setting::SignsCommits,
            b"init.defaultbranch" => Setting::DefaultBranch,
            _ => return None,
        })
    }
}

/// The value of each [`Setting`], of which the last in git's order counts.
#[derive(Clone, Default, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Values([Option<Value>; 6]);

impl Values {
    pub fn of(&self, setting: Setting) -> Option<&Value> {
        self.0[setting as usize].as_ref()
    }

    pub fn set(&mut self, setting: Setting, value: Value) {
        self.0[setting as usize] = Some(value);
    }
}

/// The condition of an `includeIf`, at most one byte longer than one that is
/// told.
pub type Condition = Rc<[u8]>;

/// A line of a file that counts.
enum Line {
    Says(Setting, Value),
    /// The file that the value names is included, under this condition if
    /// there is one.
    Includes(Option<Condition>, Value),
}

/// The lines of a file of `bytes` bytes.
struct Parsed {
    lines: Vec<Line>,
    bytes: usize,
}

impl Parsed {
    fn of(text: &[u8]) -> Result<Parsed, Unreadable> {
        let mut lines = Vec::new();
        let mut last: Option<Condition> = None;
        parse(text, &mut |key, value| {
            if let Some(setting) = Setting::of(key) {
                lines.push(Line::Says(setting, value));
            } else if key == b"include.path" {
                lines.push(Line::Includes(None, value));
            } else if let Some(condition) = condition(key) {
                // The lines under one header have one copy.
                let same = last.take().filter(|last| **last == *condition);
                let condition = same.unwrap_or_else(|| condition.into());
                last = Some(condition.clone());
                lines.push(Line::Includes(Some(condition), value));
            }
        })?;
        Ok(Parsed { lines, bytes: text.len() })
    }
}

/// The condition in the key of an `includeIf` that names a file.
fn condition(key: &[u8]) -> Option<&[u8]> {
    let condition = key.strip_prefix(b"includeif.")?.strip_suffix(b".path")?;
    Some(&condition[..condition.len().min(VALUE_MAX + 1)])
}

/// The bytes of the file at a path, or none where there is no file.
pub type Reads<'a> = dyn Fn(&Path) -> Result<Option<Vec<u8>>, Unreadable> + 'a;

/// A person's files of git's settings, each read once.
pub struct Files<'a> {
    read: &'a Reads<'a>,
    /// Those that git begins with, of which the last says what wins.
    tops: [PathBuf; 2],
    home: &'a Path,
    parsed: HashMap<PathBuf, Option<Rc<Parsed>>>,
    bytes: usize,
}

impl<'a> Files<'a> {
    /// Those of the person whose home is `home`, as `read` gives them.
    pub fn new(home: &'a Path, read: &'a Reads<'a>) -> Files<'a> {
        let tops = [home.join(".config/git/config"), home.join(".gitconfig")];
        Files { read, tops, home, parsed: HashMap::new(), bytes: 0 }
    }

    /// What the files say where the condition `under` holds and no other,
    /// and the conditions met on the way, one as often as it is met.
    ///
    /// # Errors
    ///
    /// For a file that cannot be read or is not in git's format, for a path
    /// that only git can follow, and for more or deeper files than are taken.
    pub fn values(&mut self, under: Option<&[u8]>) -> Result<(Values, Vec<Condition>), Unreadable> {
        let tops = self.tops.clone();
        let (values, conditions) = (Values::default(), Vec::new());
        let mut walk = Walk { files: self, under, values, conditions, included: 0, bytes: 0 };
        for top in &tops {
            walk.file(top, 0)?;
        }
        Ok((walk.values, walk.conditions))
    }

    fn parsed(&mut self, path: &Path) -> Result<Option<Rc<Parsed>>, Unreadable> {
        if let Some(parsed) = self.parsed.get(path) {
            return Ok(parsed.clone());
        }
        let text = (self.read)(path)?;
        self.bytes += text.as_ref().map_or(0, Vec::len);
        if self.bytes > ALL_MAX {
            return Err(Unreadable);
        }
        let parsed = text.map(|text| Parsed::of(&text)).transpose()?.map(Rc::new);
        self.parsed.insert(path.to_owned(), parsed.clone());
        Ok(parsed)
    }

    /// The path that `named` is in the file at `within`.
    fn named(&self, within: &Path, named: &[u8]) -> Result<PathBuf, Unreadable> {
        if named == b"~" {
            return Ok(self.home.to_owned());
        }
        if let Some(rest) = named.strip_prefix(b"~/") {
            // git puts the two together as text, so that `~//x` is no `/x`.
            let mut path = self.home.as_os_str().to_owned();
            path.push("/");
            path.push(OsStr::from_bytes(rest));
            return Ok(path.into());
        }
        // Another person's home, and the folder that git is installed in.
        if named.starts_with(b"~") || named.starts_with(b"%(prefix)/") || named.is_empty() {
            return Err(Unreadable);
        }
        let folder = within.parent().ok_or(Unreadable)?;
        Ok(folder.join(OsStr::from_bytes(named)))
    }
}

/// One going through the files.
struct Walk<'a, 'b> {
    files: &'a mut Files<'b>,
    under: Option<&'a [u8]>,
    values: Values,
    conditions: Vec<Condition>,
    included: usize,
    bytes: usize,
}

impl Walk<'_, '_> {
    fn file(&mut self, path: &Path, depth: usize) -> Result<(), Unreadable> {
        let Some(parsed) = self.files.parsed(path)? else { return Ok(()) };
        self.bytes += parsed.bytes;
        if depth > DEPTH_MAX || self.bytes > ALL_MAX {
            return Err(Unreadable);
        }
        for line in &parsed.lines {
            match line {
                Line::Says(setting, value) => self.values.set(*setting, value.clone()),
                Line::Includes(condition, named) => {
                    if self.holds(condition.as_ref()) {
                        self.include(path, named, depth + 1)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn holds(&mut self, condition: Option<&Condition>) -> bool {
        let Some(condition) = condition else { return true };
        if self.conditions.last().is_none_or(|last| !Rc::ptr_eq(last, condition)) {
            self.conditions.push(condition.clone());
        }
        self.under == Some(&**condition)
    }

    /// Goes through the file that `named` is in the file at `within`.
    fn include(&mut self, within: &Path, named: &Value, depth: usize) -> Result<(), Unreadable> {
        self.included += 1;
        let Value::Text(named) = named else { return Err(Unreadable) };
        if self.included > INCLUDED_MAX {
            return Err(Unreadable);
        }
        let path = self.files.named(within, named)?;
        self.file(&path, depth)
    }
}

/// The bytes of the plain file at `path`, which is opened without waiting
/// for one that is none.
///
/// # Errors
///
/// For a file that cannot be read, is no plain one or is too long.
pub fn plain(path: &Path) -> Result<Option<Vec<u8>>, Unreadable> {
    let mut options = OpenOptions::new();
    options.read(true).custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {
            return Ok(None);
        }
        Err(_) => return Err(Unreadable),
    };
    if !file.metadata().map_err(|_| Unreadable)?.is_file() {
        return Err(Unreadable);
    }
    let mut text = Vec::new();
    file.take(FILE_MAX + 1).read_to_end(&mut text).map_err(|_| Unreadable)?;
    if text.len() as u64 > FILE_MAX { Err(Unreadable) } else { Ok(Some(text)) }
}
