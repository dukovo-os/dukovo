// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether a folder is part of something that an entry in it, or in a folder
//! above it, tells: a project by its `Cargo.toml`, an album by its list. An
//! app that adds a line to the menu of files names such entries (`folders` of
//! *file_actions*, manifest.json(5)). The menus look with [`Holding`] whether
//! the line is there, and docd(8) looks with it once more before the app gets
//! anything, so that both say the same.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::is_in;
use crate::places::{home_of, is_away};
use crate::snapshots::DRIVES;

/// The most entries looked at for one question of many folders. A look takes
/// some microseconds, and a menu that waits for a thousand of them still
/// comes at once.
const LOOKS_MAX: usize = 1000;

/// The most links followed on the way to one folder: as many as a person
/// makes, and an end for those that lead in a circle.
const LINKS_MAX: usize = 8;

/// Looks for entries in folders and above them. It remembers where it was, so
/// a thousand files of one folder cost as much as one.
pub struct Holding<'a> {
    names: Vec<&'a str>,
    home: &'a str,
    known: HashMap<PathBuf, bool>,
    looks: usize,
}

impl<'a> Holding<'a> {
    /// One that looks for an entry with one of `names`, for the person whose
    /// home is at `home`.
    #[must_use]
    pub fn new(names: impl IntoIterator<Item = &'a str>, home: &'a str) -> Holding<'a> {
        let names = names.into_iter().collect();
        Holding { names, home, known: HashMap::new(), looks: 0 }
    }

    /// Whether `folder`, or one above it, holds one of the entries. The
    /// folders above are those of the place where it really is, up to the
    /// home or the drive that it is in. Only whether the entry is there
    /// counts, and nothing is opened. On another computer or a phone nothing
    /// is looked at, also not through a link, as the answer may take long;
    /// nothing is there then, and neither is it after [`LOOKS_MAX`] looks.
    pub fn has(&mut self, folder: &str) -> bool {
        if self.names.is_empty() {
            return false;
        }
        if let Some(&known) = self.known.get(Path::new(folder)) {
            return known;
        }
        let real = self.real(folder);
        let has = real.is_some_and(|real| self.look(&real));
        self.known.insert(folder.into(), has);
        has
    }

    /// Whether there is one more look, which this takes.
    fn may_look(&mut self) -> bool {
        self.looks += 1;
        self.looks <= LOOKS_MAX
    }

    /// Looks in the folder at `real` and in those above it.
    fn look(&mut self, real: &Path) -> bool {
        let Some(top) = real.to_str().map(|real| top_of(real, self.home)) else { return false };
        let mut passed = Vec::new();
        let mut has = false;
        for folder in real.ancestors() {
            if let Some(&known) = self.known.get(folder) {
                has = known;
                break;
            }
            passed.push(folder.to_path_buf());
            for at in 0..self.names.len() {
                if !self.may_look() {
                    return false;
                }
                has |= folder.join(self.names[at]).symlink_metadata().is_ok();
            }
            if has || folder == Path::new(top) {
                break;
            }
        }
        self.known.extend(passed.into_iter().map(|folder| (folder, has)));
        has
    }

    fn real(&mut self, folder: &str) -> Option<PathBuf> {
        real(Path::new(folder), |next| !is_away(next) && self.may_look())
    }
}

/// Where `path` really is, with each link on the way followed by its words
/// alone, so that one to another computer does not ask it: none where
/// something on the way is not there or `may_go` says no of it.
pub fn real(path: &Path, mut may_go: impl FnMut(&str) -> bool) -> Option<PathBuf> {
    let mut real = PathBuf::from("/");
    let mut left = parts_of(path);
    let mut links = 0;
    while let Some(part) = left.pop() {
        if part == ".." {
            real.pop();
            continue;
        }
        let next = real.join(part);
        if !may_go(next.to_str()?) {
            return None;
        }
        if !next.symlink_metadata().ok()?.is_symlink() {
            real = next;
            continue;
        }
        links += 1;
        if links > LINKS_MAX {
            return None;
        }
        let to = next.read_link().ok()?;
        if to.is_absolute() {
            real = PathBuf::from("/");
        }
        left.extend(parts_of(&to));
    }
    Some(real)
}

/// The names in `path`, and `..` where it goes up, the last one first.
fn parts_of(path: &Path) -> Vec<OsString> {
    let parts = path.components().rev().filter_map(|part| match part {
        Component::Normal(name) => Some(name.to_owned()),
        Component::ParentDir => Some("..".into()),
        _ => None,
    });
    parts.collect()
}

/// The highest folder that is looked in for `real`, which has no link on its
/// way: the home it is in, or its drive.
#[must_use]
pub fn top_of<'a>(real: &'a str, home: &'a str) -> &'a str {
    let home = home_of(real, home);
    if is_in(real, home) {
        return home;
    }
    let on_drive = real.strip_prefix(DRIVES).and_then(|rest| rest.strip_prefix('/'));
    on_drive.map_or("/", |rest| {
        let name = rest.split('/').next().unwrap_or_default();
        &real[..DRIVES.len() + 1 + name.len()]
    })
}

#[cfg(test)]
mod tests;
