// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of a home the desktop runs or goes by, which an app that has the
//! home reads and does not change (ADR 1214).
//!
//! A command that one of [`PLACES`] names starts outside every sandbox, as
//! the person: a launcher of their own at a press, what `desktop.json`
//! starts at sign-in, a key of `windowd.json`, a line the Run box offers.
//! So an app that has all of the person's files (`files.home`), or a folder
//! that one of these places leads into, has them to read alone, and the
//! rest of the folder as it is. [`Guarded::of`] finds the places for one
//! run, [`Guarded::within`] gives what goes into the app's view on top of a
//! folder that it may change, and [`laid`] both for all that a run is given:
//! `bundle run`'s sandbox and a Linux bundle's view attach it, and reach(1)
//! tells it.
//!
//! The view holds each place as a name of its own, attached and locked.
//! What holds against each way round:
//!
//! - **The folder is renamed** (`mv ~/.config ~/.config2`), or a link is put
//!   in its place. Every folder on the way to a place is the view's own,
//!   with the folder of the home under it (ADR 0640). A name of the view's
//!   is neither renamed, removed nor replaced; the others in the folder are
//!   the home's, which the app writes.
//! - **The place is not there yet.** Its name has [`NOTHING`] on it, an
//!   empty device that takes no writes, so the app cannot make it. The
//!   folders are made before the app starts ([`make_folders`]), so that it
//!   has a `~/.config` to keep things in.
//! - **The person's own Settings replaces the file,** by a rename, while
//!   the app runs. What is attached is a file and not its name, so the app
//!   goes on reading the file that was there when it started. The name
//!   stays the view's, and no name of the view leads to the new file. The
//!   new file is written in a folder of its own
//!   ([`settings_file::written_in`]), whose name has [`NOTHING`] on it too:
//!   in a folder that the app has, it could open the file, or give it a
//!   second name, before it is the settings file.
//! - **The way goes through links,** as for a person who keeps their
//!   settings elsewhere. Each link and each folder that the desktop goes
//!   through is held, and the file is guarded where it is as well as by the
//!   name of the link. In the view a link on the way is the folder it leads
//!   to. A launcher's file that is a link is followed in the same way.
//! - **Another path to the same folder.** A home is found by its real path,
//!   so its name in the accounts' list may go through a link. Every other
//!   folder that the app may change (a folder of the person's or of
//!   `/shared`, the drives) is compared with the folders on the way by what
//!   they are and not by their paths, so that a disk mounted twice is seen
//!   too. The folder that bundled gives an app for its data is not of the
//!   home, and a link that the app makes in it leads through the view as
//!   any other.
//! - **A second name for the file.** `link` refuses a file reached through a
//!   read-only place (ADR 1214).
//! - **A view of the app's own making.** A copy of its view keeps a locked
//!   place locked, and so does a Linux program's mount namespace; a bind of
//!   a folder takes the locked places in it along, or is refused (ADR 0639).
//!
//! It does not hold what a place names: a script in the home that a launcher
//! runs is a file as any other, as is a shell's start-up file, which the
//! permission's card says. Nor does it hold a place that the person moves
//! somewhere else while the app runs, or a file that some other program,
//! such as an editor, writes under another name in `~/.config` and then
//! renames: the app sees that file until it has its name.
//!
//! If an app cannot write where it should, or starts with "attaching", look
//! at what [`Guarded::within`] gives for the home. The boot test
//! `desktop-files` tries each way round.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;

use launchers::own;

use super::run::{Given, SHARED, VOLUMES};

/// Where desktopd keeps what it remembers, below a home: the lines that the
/// Run box offers, and what ran when the person signed out.
const DESKTOP_STATE: &str = ".local/state/desktopd";

/// What a place is, which says how it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A settings file, whose new version is written beside it.
    Settings,
    /// A folder of files, each written in it.
    Folder,
    /// A file in such a folder that is a link.
    Linked,
}

/// What the desktop runs or goes by, below a home.
const PLACES: [(&str, Kind); 4] = [
    (settings_file::desktop::PERSONAL, Kind::Settings),
    (settings_file::windows::PERSONAL, Kind::Settings),
    (own::PERSONAL, Kind::Folder),
    (DESKTOP_STATE, Kind::Folder),
];

/// What an app finds at a name where the home has nothing it may see: a
/// device that every app has, which reads as an empty file.
pub const NOTHING: &str = "/devices/null";

/// How many links are followed on the way to a place, which is how many the
/// kernel follows.
const LINKS_MOST: usize = 40;

/// A place in the home, or on the way to one.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    /// The real path of the folder it is in, or that the link is in which
    /// it is reached by.
    folder: String,
    /// Its path: that folder's, then its name in it, with what follows a
    /// link.
    path: String,
    /// The real path of what the app finds there, or [`NOTHING`].
    from: String,
    /// Whether it is a folder on the way, whose other names the app writes.
    way: bool,
}

/// What goes into an app's view on top of a folder that it may change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// Where in the view.
    pub at: String,
    /// The real path of what is there, or [`NOTHING`].
    pub from: String,
    /// Whether it is a folder on the way to a place: it goes under the
    /// view's own folder, to change, and what is in it on top. Else it is
    /// attached, to read alone.
    pub way: bool,
}

/// The places of one home that the desktop runs or goes by, and every
/// folder and link on the way to them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guarded {
    places: Vec<Place>,
}

/// Makes the folders that the places in `home` are in, for the person alone,
/// where they are missing: in a view, a name on the way to a place takes new
/// files only if the home has the folder.
pub fn make_folders(home: &str) {
    for (place, kind) in PLACES {
        let place = Path::new(home).join(place);
        let folder = if kind == Kind::Settings { place.parent() } else { Some(&*place) };
        let Some(folder) = folder else { continue };
        // On a full disk, or in a home that takes no changes, the app finds
        // nothing there, and makes nothing there either.
        let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(folder);
    }
}

/// The real path of `path`, in the text that every name on Dukovo is.
fn real(path: &str) -> Option<String> {
    fs::canonicalize(path).ok()?.into_os_string().into_string().ok()
}

/// What tells the folder at `path` from every other one.
fn identity(path: &str) -> Option<(u64, u64)> {
    fs::metadata(path).ok().map(|found| (found.dev(), found.ino()))
}

/// `name` in the folder `folder`, which is empty for the root.
fn joined(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

/// The folder that `path` is in, empty for the root.
fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// Whether `path` is in the folder `folder`.
fn is_in(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder.trim_end_matches('/')).is_some_and(|rest| rest.starts_with('/'))
}

/// The names in `path` that a walk takes, the last one first.
fn names_of(path: &str) -> impl Iterator<Item = String> {
    path.split('/').rev().filter(|name| !matches!(*name, "" | ".")).map(String::from)
}

/// The files that desktopd reads in `folder` and that are links: as many as
/// it reads there at the most.
fn linked_files(folder: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_symlink()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.') && name.strip_suffix(".json").is_some())
        .collect();
    names.sort();
    names.truncate(own::FILES_MAX);
    names
}

impl Guarded {
    /// None, for a program that reaches what its person does.
    pub const NONE: Guarded = Guarded { places: Vec::new() };

    /// The places in `home`, as they are now.
    #[must_use]
    pub fn of(home: &str) -> Guarded {
        let mut guarded = Guarded::NONE;
        // A home that is not there gives an app nothing.
        let Some(home) = real(home) else { return guarded };
        for (place, kind) in PLACES {
            guarded.follow(&home, place, kind);
            if kind == Kind::Folder {
                for name in linked_files(&joined(&home, place)) {
                    guarded.follow(&home, &joined(place, &name), Kind::Linked);
                }
            }
        }
        guarded
    }

    /// Walks from `home` to `place` as the desktop does, through each link,
    /// and keeps every name it passes.
    fn follow(&mut self, home: &str, place: &str, kind: Kind) {
        let mut here = home.to_string();
        let mut left: Vec<String> = names_of(place).collect();
        let mut links = 0;
        while let Some(name) = left.pop() {
            if name == ".." {
                here.truncate(folder_of(&here).len());
                continue;
            }
            let path = joined(&here, &name);
            // What cannot be looked at now may be once the app has changed
            // its folder's mode, so it counts as what is not there.
            let Ok(found) = fs::symlink_metadata(&path) else {
                self.nothing(&here, path);
                if left.is_empty() {
                    self.written_beside(&here, &here, &name, kind);
                }
                return;
            };
            if found.is_symlink() {
                self.through_link(&here, path.clone(), &left, kind);
                links += 1;
                let target = fs::read_link(&path).ok();
                let target = target.and_then(|target| target.into_os_string().into_string().ok());
                // One that leads nowhere is held as it is.
                let Some(target) = target.filter(|_| links <= LINKS_MOST) else { return };
                if target.starts_with('/') {
                    here.clear();
                }
                left.extend(names_of(&target));
            } else if found.is_dir() && !left.is_empty() {
                self.way(&here, path.clone(), path.clone());
                here = path;
            } else {
                self.read_alone(&here, path.clone(), path);
                if left.is_empty() && !found.is_dir() {
                    self.written_beside(&here, &here, &name, kind);
                }
                return;
            }
        }
        // The way ended with a `..`, at the folder it led to.
        self.read_alone(folder_of(&here), here.clone(), here.clone());
    }

    /// The link at `path`, in the folder `folder`, and the names `left`
    /// after it: the view has what the link leads to at its name, so the
    /// place is beneath that name too.
    fn through_link(&mut self, folder: &str, path: String, left: &[String], kind: Kind) {
        let mut path = path;
        // A `..` leaves what the link leads to, and the walk goes on there.
        let mut after = left.iter().rev().take_while(|name| *name != "..").peekable();
        let ends = left.iter().all(|name| name != "..");
        loop {
            let Some(from) = real(&path) else {
                self.nothing(folder, path.clone());
                break;
            };
            let is_folder = Path::new(&from).is_dir();
            if !is_folder || (after.peek().is_none() && ends) {
                self.read_alone(folder, path.clone(), from);
                if is_folder {
                    return;
                }
                break;
            }
            self.way(folder, path.clone(), from);
            let Some(name) = after.next() else { return };
            path = joined(&path, name);
        }
        if ends && after.next().is_none() {
            let (within, name) = path.rsplit_once('/').unwrap_or(("", &path));
            self.written_beside(folder, within, name, kind);
        }
    }

    /// The folder beside the settings file `name` of `within` that a new
    /// version of it is written in.
    fn written_beside(&mut self, folder: &str, within: &str, name: &str, kind: Kind) {
        if kind == Kind::Settings {
            self.nothing(folder, joined(within, &settings_file::written_in(name)));
        }
    }

    /// The folder `from` at `path`, on the way to a place: nothing if the
    /// person may not look into it, as for [`Guarded::to_read`].
    fn way(&mut self, folder: &str, path: String, from: String) {
        if sysapi::fs::check_access(Path::new(&from), libc::R_OK | libc::X_OK).is_err() {
            return self.nothing(folder, path);
        }
        self.places.push(Place { folder: folder.into(), path, from, way: true });
    }

    fn nothing(&mut self, folder: &str, path: String) {
        self.places.push(Place { folder: folder.into(), path, from: NOTHING.into(), way: false });
    }

    /// `from` at `path`, to read alone: nothing if the person may not read
    /// it, as it cannot be opened for the view.
    fn read_alone(&mut self, folder: &str, path: String, from: String) {
        if sysapi::fs::check_access(Path::new(&from), libc::R_OK).is_err() {
            return self.nothing(folder, path);
        }
        self.places.push(Place { folder: folder.into(), path, from, way: false });
    }

    /// What goes on top of the folder `root`, which an app may change and
    /// finds at its path, outer places first: nothing for one that none of
    /// the places is in. `root` itself, to read alone, when it is one of the
    /// places or in one.
    #[must_use]
    pub fn within(&self, root: &str) -> Vec<Shown> {
        if self.places.is_empty() {
            return Vec::new();
        }
        let (Some(folder), Some(path)) = (identity(root), real(root)) else { return Vec::new() };
        let whole = |place: &&Place| {
            !place.way && (identity(&place.path) == Some(folder) || is_in(&path, &place.path))
        };
        if self.places.iter().any(|place| whole(&place)) {
            return vec![Shown { at: root.into(), from: path, way: false }];
        }
        // By depth and path, what is read alone before a folder on the way.
        let mut found: BTreeMap<(usize, String, bool), String> = BTreeMap::new();
        for place in &self.places {
            let mut above = place.folder.as_str();
            loop {
                if identity(if above.is_empty() { "/" } else { above }) == Some(folder) {
                    let rest = place.path[above.len()..].trim_start_matches('/');
                    let at = joined(root, rest);
                    found.insert((at.matches('/').count(), at, place.way), place.from.clone());
                    break;
                }
                if above.is_empty() {
                    break;
                }
                above = folder_of(above);
            }
        }
        let mut shown: Vec<Shown> = Vec::new();
        for ((_, at, way), from) in found {
            // Nothing goes beneath what is attached, which holds all of it.
            let held = |over: &Shown| over.at == at || (!over.way && is_in(&at, &over.at));
            if !shown.iter().any(held) {
                shown.push(Shown { at, from, way });
            }
        }
        shown
    }

    /// Whether an app that may change the folder `root` has the file at the
    /// real path `path` in it to read alone.
    #[must_use]
    pub fn reads_alone(&self, root: &str, path: &str) -> bool {
        let shown = self.within(root);
        shown.iter().any(|place| !place.way && (place.at == path || is_in(path, &place.at)))
    }
}

/// A folder of the person's that a run is given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Laid {
    /// Its path, the same in the view.
    pub path: String,
    pub write: bool,
    /// What goes on top of it, which it then goes under (ADR 0640).
    pub shown: Vec<Shown>,
}

/// The folders of the person's that `given` gives a run, whose home is
/// `home`, with what goes on top of each: all of their files, or the folders
/// given, then the drives and the folders of `/shared` that are there.
#[must_use]
pub fn laid(given: &Given, home: &str, guarded: &Guarded) -> Vec<Laid> {
    let mut folders: Vec<(String, bool)> = Vec::new();
    if given.home {
        folders.push((home.into(), true));
    } else {
        let own = given.folders.iter();
        folders.extend(own.map(|(folder, write)| (joined(home, folder), *write)));
    }
    let shared = given.shared.iter().map(|(folder, write)| (joined(SHARED, folder), *write));
    let volumes = given.volumes.then(|| (VOLUMES.to_string(), true));
    let there = |(path, _): &(String, bool)| fs::symlink_metadata(path).is_ok();
    folders.extend(volumes.into_iter().chain(shared).filter(there));
    folders
        .into_iter()
        .map(|(path, write)| {
            let shown = if write { guarded.within(&path) } else { Vec::new() };
            // One that is a place itself is read, with nothing on top.
            let whole = shown.first().is_some_and(|first| first.at == path);
            Laid { write: write && !whole, shown: if whole { Vec::new() } else { shown }, path }
        })
        .collect()
}

#[cfg(test)]
mod tests;
