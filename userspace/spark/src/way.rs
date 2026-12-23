// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How Spark opens and makes the places of a service's view: a part of
//! the path at a time, each from the folder before it, which stays open
//! ([`manifest::way`], ADR 1156).
//!
//! A path opened whole follows every link on it, at each start, and a
//! service that acts for root would be given whatever a person's program
//! has put a link to since the file was written. So a container's folder is
//! opened through no link, any other place through links that root alone, or
//! the service's own account, may have made, and a folder is made and given
//! to an account through the handle to it, not through its name.

use alloc::format;
use alloc::string::{String, ToString};

use libradix::abi::capability::Rights;
use libradix::abi::directory::{FileKind, OpenFlags};
use libradix::abi::errors::File as FileError;
use manifest::way::{self, Folder, Kind, Part, Rule};
use radix_rt::fs::{Dir, File, Stat};

use crate::views::Account;

/// The rights of the folders on the way: all that what is opened from them
/// may ask for. The kernel checks each use of them, not the opening.
const ALONG: Rights = Rights::READ.union(Rights::WRITE).union(Rights::CONTROL);

/// A directory or a file, held while it is attached.
pub enum Held {
    /// A directory.
    Dir(Dir),
    /// A file or a device.
    File(File),
}

impl Held {
    /// Its slot.
    pub fn slot(&self) -> u32 {
        match self {
            Held::Dir(dir) => dir.slot(),
            Held::File(file) => file.slot(),
        }
    }
}

/// A folder on the way.
struct Along(Dir);

impl Along {
    fn start(root: &Dir) -> Result<Along, String> {
        root.open_dir(".", ALONG).map(Along).map_err(|err| err.to_string())
    }
}

/// What `stat` shows of a part of a path.
fn part(stat: &Stat) -> Part {
    let kind = match stat.kind {
        FileKind::Directory => Kind::Folder,
        FileKind::File => Kind::File,
        FileKind::BlockDevice | FileKind::CharDevice => Kind::Device,
        FileKind::Symlink => Kind::Link,
        _ => Kind::Other,
    };
    Part { kind, owner: stat.owner, mode: stat.mode.into() }
}

impl Folder for Along {
    fn this(&self) -> Result<Part, String> {
        self.0.stat(".").map(|stat| part(&stat)).map_err(|err| err.to_string())
    }

    fn look(&self, name: &str) -> Result<Option<Part>, String> {
        match self.0.stat_link(name) {
            Ok(stat) => Ok(Some(part(&stat))),
            Err(err) if err.is(FileError::NotFound) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    fn enter(&self, name: &str) -> Result<Along, String> {
        let opened = self.0.open_dir_with(name, OpenFlags::NO_FOLLOW, ALONG);
        opened.map(Along).map_err(|err| err.to_string())
    }

    fn target(&self, name: &str) -> Result<String, String> {
        let target = self.0.read_link(name).map_err(|err| err.to_string())?;
        String::from_utf8(target).map_err(|_| "a link whose target is not UTF-8".into())
    }

    fn make(&self, name: &str) -> Result<(), String> {
        self.0.make_dir(name).map_err(|err| err.to_string())
    }
}

/// Opens the directory or file at `path` beneath `base`, as `rule` lets
/// the way there go, with `rights`.
pub fn open(base: &Dir, path: &str, rights: Rights, rule: Rule) -> Result<Held, String> {
    let end = way::walk(|| Along::start(base), &format!("/{path}"), rule, false)?;
    let failed = |err| format!("{}: {err}", end.path);
    let (folder, name) = (&end.folder.0, end.name.as_str());
    let held = if end.kind == Kind::Folder {
        Held::Dir(folder.open_dir_with(name, OpenFlags::NO_FOLLOW, rights).map_err(failed)?)
    } else {
        // A named pipe that took a file's place since the walk would hold
        // Spark up until something wrote to it. A device keeps the flags
        // it is opened with.
        let waits = OpenFlags::NO_FOLLOW.union(OpenFlags::NO_TERMINAL);
        let flags =
            if end.kind == Kind::Device { waits } else { waits.union(OpenFlags::NON_BLOCKING) };
        Held::File(folder.open(name, flags, rights).map_err(failed)?)
    };
    if matches!(rule, Rule::Container { .. }) {
        let stat = match &held {
            Held::Dir(dir) => dir.stat("."),
            Held::File(file) => file.stat(),
        };
        way::check_end(&end.path, part(&stat.map_err(failed)?), rule)?;
    }
    Ok(held)
}

/// Opens the directory at `path` beneath `base`, as [`open`] does.
pub fn open_dir(base: &Dir, path: &str, rights: Rights, rule: Rule) -> Result<Dir, String> {
    match open(base, path, rights, rule)? {
        Held::Dir(dir) => Ok(dir),
        Held::File(_) => Err(format!("/{path} is not a folder")),
    }
}

/// Makes the folder at `path` beneath Spark's `root`, if it is not there,
/// and each on the way, and gives it to `owner`, for it alone, if there is
/// one. Links are followed only where root alone may have made them, so
/// that nobody has Spark make a folder, or give one, where they choose.
pub fn make(root: &Dir, path: &str, owner: Option<&Account>) -> Result<(), String> {
    let rule = Rule::Service { user: 0 };
    let end = way::walk(|| Along::start(root), &format!("/{path}"), rule, true)?;
    let (Some(made), Some(account)) = (end.made, owner) else { return Ok(()) };
    made.0
        .set_access(".", Some(account.user), Some(account.group), Some(0o700))
        .map_err(|err| format!("cannot give {} to its account: {err}", end.path))
}
