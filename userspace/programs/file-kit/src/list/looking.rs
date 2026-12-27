// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From what the disk says of a file to a row's [`Item`] and [`Facts`].
//!
//! Every call here may wait for a drive, so only the threads of a folder
//! make them. Nothing here follows a link but to ask what is there, and
//! that not on another computer: one dead server would hold up every folder
//! with a link to it.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::sync::Arc;

use file_types::marks::{self, Origin};
use file_work::plan::{Moment, Seen};
use libc::mode_t;
use sysapi::dir::{Dir, c_name};

use super::item::{Access, Facts, Item, Leads, May, There, What};
use crate::drives::Mounts;
use crate::kinds;
use crate::language::Language;
use crate::names::{self, Name};

/// The file with the names a folder hides, a name in each line.
pub(super) const HIDDEN: &str = ".hidden";
/// The most bytes of it that are read.
const HIDDEN_MAX: u64 = 1 << 20;

/// A folder that is open, with its path.
pub(super) struct At {
    pub(super) dir: Dir,
    pub(super) path: String,
}

/// What looks at files: the person's language and what was found out before.
pub(super) struct Eye {
    language: Language,
    /// What the owners are called that were met.
    owners: HashMap<u32, Arc<str>>,
    mounts: Mounts,
    /// The names in the folder that a look at could wait for ever for:
    /// another computer is attached there.
    far: HashSet<String>,
}

/// The folders that files of many are in, each opened once for all of its
/// files that follow one another.
#[derive(Default)]
pub(super) struct Folders(Option<(String, Option<At>)>);

impl Folders {
    /// The folder at `path`, if it can be opened.
    pub(super) fn at(&mut self, path: &str) -> Option<&At> {
        if self.0.as_ref().is_none_or(|(at, _)| at != path) {
            let dir = Dir::open(path).ok();
            let at = dir.map(|dir| At { dir, path: path.to_owned() });
            self.0 = Some((path.to_owned(), at));
        }
        self.0.as_ref()?.1.as_ref()
    }
}

/// What the type in `mode` is.
pub(super) fn what(mode: mode_t) -> What {
    match mode & libc::S_IFMT {
        libc::S_IFREG => What::File,
        libc::S_IFDIR => What::Folder,
        libc::S_IFLNK => What::Link,
        _ => What::Special,
    }
}

/// What tells the file with the status `status` from others.
pub(super) fn identity(status: &libc::stat) -> (u64, u64) {
    (status.st_dev, status.st_ino)
}

/// The names that the folder's `.hidden` file lists.
pub(super) fn hidden_names(dir: &Dir) -> HashSet<String> {
    let Ok((bytes, _)) = dir.read(HIDDEN, HIDDEN_MAX) else { return HashSet::new() };
    let lines = String::from_utf8_lossy(&bytes);
    lines.lines().filter(|line| !line.is_empty()).map(str::to_owned).collect()
}

impl Eye {
    pub(super) fn new(language: Language) -> Eye {
        let (mounts, far) = (Mounts::default(), HashSet::new());
        Eye { language, owners: HashMap::new(), mounts, far }
    }

    /// Finds out what is attached where, before a look at the folder
    /// `path`.
    pub(super) fn look_around(&mut self, path: &str) -> &Mounts {
        self.mounts = Mounts::now();
        self.far = self.mounts.far_in(path);
        &self.mounts
    }

    /// Whether `path` is on another computer.
    pub(super) fn is_on_far(&self, path: &str) -> bool {
        self.mounts.is_far(path)
    }

    /// Whether `name` in the folder is not to be asked anything.
    pub(super) fn is_far(&self, name: &str) -> bool {
        self.far.contains(name)
    }

    /// The row of a file of which only this is known. `key` is its name, or
    /// its path in the Trash and in a search.
    pub(super) fn item(&self, key: Name, name: Name, what: What, hidden: bool) -> Item {
        let sort_key = self.language.sort_key(&name).into();
        let kind = kinds::of(&name, what, None);
        let hidden = hidden || name.starts_with('.');
        Item {
            key,
            name,
            what,
            kind,
            hidden,
            facts: None,
            inside: None,
            trashed: None,
            found: None,
            opened: None,
            sort_key,
        }
    }

    /// What `name` in the folder `at` is and what is known of it; none if it
    /// is not there.
    pub(super) fn facts(&mut self, at: &At, name: &str) -> io::Result<Option<(What, Facts)>> {
        let Some(status) = at.dir.stat_at(name)? else { return Ok(None) };
        let what = what(status.st_mode);
        let leads = if what == What::Link { self.leads(at, name) } else { None };
        Ok(Some((what, self.facts_of(&status, what, leads))))
    }

    fn facts_of(&mut self, status: &libc::stat, what: What, leads: Option<Leads>) -> Facts {
        let moment = |seconds, part| Moment(seconds, u32::try_from(part).unwrap_or(0));
        let size = u64::try_from(status.st_size).unwrap_or(0);
        let modified = moment(status.st_mtime, status.st_mtime_nsec);
        let (dev, ino) = identity(status);
        let changed = moment(status.st_ctime, status.st_ctime_nsec);
        Facts {
            size: if what == What::File { size } else { 0 },
            on_drive: u64::try_from(status.st_blocks).unwrap_or(0) * 512,
            modified,
            made: None,
            mode: status.st_mode,
            owner: (status.st_uid, status.st_gid),
            owner_name: self.owner(status.st_uid),
            leads,
            seen: Some(Seen { dev, ino, folder: what == What::Folder, size, modified, changed }),
            access: None,
        }
    }

    /// What the person with the number `uid` is called, or the number.
    pub(super) fn owner(&mut self, uid: u32) -> Arc<str> {
        let name = self.owners.entry(uid).or_insert_with(|| {
            let user = sysapi::users::user_by_id(uid).ok().flatten();
            user.map_or_else(|| uid.to_string(), |user| user.name).into()
        });
        Arc::clone(name)
    }

    /// Where the link `name` in `at` leads.
    fn leads(&self, at: &At, name: &str) -> Option<Leads> {
        let to = at.dir.read_link(name).ok()??.to_string_lossy().into_owned();
        let path = target(&at.path, &to);
        let here = self.mounts.top(&at.path) == self.mounts.top(&path);
        if !here && self.mounts.is_far(&path) {
            return Some(Leads { to, there: There::NotAsked });
        }
        let found = c_name(name).and_then(|name| sysapi::fs::stat_at(&at.dir, &name));
        let there = match found {
            Ok(status) => There::Is(what(status.st_mode)),
            Err(error) if error.raw_os_error() == Some(libc::EACCES) => There::NotAsked,
            Err(_) => There::Nothing,
        };
        Some(Leads { to, there })
    }
}

/// When the file `name` in `at` was made, if its drive says it.
pub(super) fn made(at: &At, name: &str) -> Option<Moment> {
    at.dir.made_at(name).ok()?.map(|made| names::moment(made.into()))
}

/// What the person may do with the file `name` in `at`, which has the
/// facts `facts`.
pub(super) fn access(at: &At, name: &str, what: What, facts: &Facts) -> Access {
    let path = file_work::join(&at.path, name);
    let what = match facts.leads.as_ref().map(|leads| leads.there) {
        Some(There::Is(what)) => what,
        // Whether it opens is found out when somebody tries.
        Some(There::Nothing | There::NotAsked) => {
            return Access { may: May { open: true, change: true }, ..Access::default() };
        }
        None => what,
    };
    let acts = what == What::File && kinds::of(name, what, Some(facts)).is_run();
    Access {
        may: may(&path, what),
        shared: at
            .dir
            .xattr_at(name, acl::ACCESS)
            .is_ok_and(|value| acl::Acl::from_value(&value).is_some_and(|acl| acl.has_named())),
        downloaded: acts && origin(at, name).is_some_and(|origin| origin.asks_first()),
    }
}

/// Where the file `name` in `at` came from, if it has a mark of that.
fn origin(at: &At, name: &str) -> Option<Origin> {
    let mark = |attribute| at.dir.xattr_at(name, attribute).ok();
    Origin::of_values(mark(marks::URL).as_deref(), mark(marks::ZONE).as_deref())
}

/// What the person may do with the `what` at `path`.
pub(super) fn may(path: &str, what: What) -> May {
    let may = |mode| sysapi::fs::access(Path::new(path), mode);
    match what {
        What::Folder => {
            May { open: may(libc::R_OK | libc::X_OK), change: may(libc::W_OK | libc::X_OK) }
        }
        _ => May { open: may(libc::R_OK), change: may(libc::W_OK) },
    }
}

/// The path that a link in `folder` holding `to` leads to, as far as the
/// names tell.
fn target(folder: &str, to: &str) -> String {
    let mut path = if to.starts_with('/') { String::new() } else { folder.to_owned() };
    for part in to.split('/').filter(|part| !matches!(*part, "" | ".")) {
        if part == ".." {
            path.truncate(path.rfind('/').unwrap_or(0));
        } else {
            path = file_work::join(&path, part);
        }
    }
    if path.is_empty() { "/".to_owned() } else { path }
}

#[cfg(test)]
mod tests {
    use super::target;

    #[test]
    fn a_link_leads_from_its_folder() {
        assert_eq!(target("/users/dana", "notes"), "/users/dana/notes");
        assert_eq!(target("/users/dana", "../kim/./notes"), "/users/kim/notes");
        assert_eq!(target("/users", "../../.."), "/");
        assert_eq!(target("/", "a//b"), "/a/b");
        assert_eq!(target("/users/dana", "/volumes/STICK"), "/volumes/STICK");
    }
}
