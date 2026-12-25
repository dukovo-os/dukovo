// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which open file a worker is given for a path, and where that file is.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use file_job::files::Files;
use file_job::system::System;
use file_work::inside::Nothing;
use file_work::{join, split};

use super::kept::Key;

/// Where a file is, as far as its picture goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// On the drive that pictures are kept on. Only of these are they kept:
    /// what is on a stick, or on a disk with a lock of its own, is not to be
    /// seen here once that is gone.
    Ours,
    /// On another drive of this computer's.
    Here,
    /// On another computer, a phone, or whatever else a program shows as
    /// files.
    Away,
}

/// The drive that pictures are kept on.
#[derive(Debug)]
pub struct Ours {
    /// The number of the filesystem that the folder is on.
    device: Option<u64>,
    /// What it is on, which one Btrfs with several such numbers shares.
    drive: String,
}

impl Ours {
    /// The drive that `folder` is on.
    #[must_use]
    pub fn of(folder: &Path) -> Ours {
        let device = fs::metadata(folder).ok().map(|about| about.dev());
        let drive = folder.to_str().map(|folder| System.drive(folder).source);
        Ours { device, drive: drive.unwrap_or_default() }
    }

    /// The place of the file at `path`, which `about` is about.
    fn place(&self, path: &str, about: &Metadata) -> Place {
        let drive = System.drive(path);
        let is_same = !drive.source.is_empty() && drive.source == self.drive;
        if drive.remote {
            Place::Away
        } else if is_same || self.device == Some(about.dev()) {
            Place::Ours
        } else {
            Place::Here
        }
    }
}

/// How many links are followed on the way to a file, as the kernel does.
const LINKS_MAX: usize = 40;

/// Whether links on the way of `path` lead to another computer, which is
/// asked nothing for that: one that is off never answers.
#[must_use]
pub fn leads_away(path: &str) -> bool {
    leads_to(path, |at| System.drive(at).remote)
}

/// Whether links on the way of `path` lead to a place that `is_there`.
pub(super) fn leads_to(path: &str, is_there: impl Fn(&str) -> bool) -> bool {
    let parts = |path: &str| path.split('/').rev().map(str::to_owned).collect::<Vec<_>>();
    let mut rest = parts(path);
    let (mut at, mut links) = (String::from("/"), 0);
    while let Some(part) = rest.pop() {
        match &*part {
            "" | "." => continue,
            ".." => {
                at = split(&at).map_or_else(|| "/".to_owned(), |(folder, _)| folder.to_owned());
                continue;
            }
            _ => {}
        }
        let next = join(&at, &part);
        // The place that was asked for is known by its path already.
        if links > 0 && is_there(&next) {
            return true;
        }
        match fs::read_link(&next) {
            Ok(target) => {
                links += 1;
                let Some(target) = target.to_str().filter(|_| links <= LINKS_MAX) else {
                    return false;
                };
                if target.starts_with('/') {
                    "/".clone_into(&mut at);
                }
                rest.extend(parts(target));
            }
            Err(_) => at = next,
        }
    }
    false
}

/// A file to read the inside of.
#[derive(Debug)]
pub struct Source {
    /// It, open to be read.
    pub file: File,
    /// What it is called, which says what it is where its bytes do not.
    pub name: String,
    /// What it is known by.
    pub key: Key,
    /// How many bytes it has.
    pub size: u64,
    /// Where it is, whatever links the path went by.
    pub place: Place,
}

impl Source {
    /// The file at `path`, by what is `ours`.
    ///
    /// # Errors
    ///
    /// [`Nothing::Unread`] when it cannot be opened, [`Nothing::Unknown`]
    /// for a folder or a device.
    pub fn open(path: &str, ours: &Ours) -> Result<Source, Nothing> {
        let unread = |_: io::Error| Nothing::Unread;
        let real = System.real(path).map_err(unread)?;
        let mut options = OpenOptions::new();
        // Nobody may ever write to a pipe that waits for it.
        let file = options.read(true).custom_flags(libc::O_NONBLOCK).open(&real);
        let file = file.map_err(unread)?;
        let about = file.metadata().map_err(unread)?;
        if !about.is_file() {
            return Err(Nothing::Unknown);
        }
        let place = ours.place(&real, &about);
        // What a link to it is called says less.
        let (_, name) = split(&real).ok_or(Nothing::Unknown)?;
        let name = name.to_owned();
        Ok(Source { file, name, key: Key::of(&about), size: about.len(), place })
    }
}
