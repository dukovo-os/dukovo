// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of a home the desktop runs or goes by, which an app that has the
//! home reads and does not change (ADR 1214).
//!
//! A command that one of [`PLACES`] names starts outside every sandbox, as
//! the person: a launcher of their own at a press, what `desktop.json`
//! starts at sign-in, a key of `windowd.json`, a line the Run box offers.
//! The window server lays the screens that its note of a trial names with no
//! question (ADR 1219). Put back, in Settings and after a Stop, writes into
//! those settings what the notes of who changed them say was there. bundled(8)
//! takes a folder in `~/app-data` for the data of the app of its name, as that
//! app first runs (ADR 1099). So an app that has all of the person's files (`files.home`), or a folder that one of
//! these places leads into, has them to read alone, and the rest of the
//! folder as it is. [`Guarded::of`] finds the places for one run,
//! [`Guarded::within`] gives what goes into the app's view on top of a folder
//! that it may change, and [`laid`] both for all that a run is given: `bundle
//! run`'s sandbox and a Linux bundle's view attach it, and reach(1) tells it.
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
//! - **The writers are kept out.** Each holds the lock of a file beside the
//!   settings file ([`settings_file::locked_by`]), whose name has [`NOTHING`]
//!   on it as well. An app that had it could hold the lock for good or put a
//!   link there, and nobody could change a setting, also after the app has
//!   ended; or take it away, and two would write at once.
//! - **The way goes through links,** as for a person who keeps their
//!   settings elsewhere. Each link and each folder that the desktop goes
//!   through is held, and the file is guarded where it is as well as by the
//!   name of the link. In the view a link on the way is the folder it leads
//!   to. A launcher's file that is a link is followed in the same way.
//! - **A link leads out of what the app is given,** as a `~/.config` does
//!   that is a folder of `/shared`, for an app that has the home alone. The
//!   name has [`NOTHING`] on it: the person gave the app no file there. If
//!   they gave it the folder to read, it reads all of it there.
//! - **Another path to the same folder.** A home is found by its real path,
//!   so its name in the accounts' list may go through a link. Every other
//!   folder that the app may change (a folder of the person's or of
//!   `/shared`, the drives) is compared with the folders on the way by what
//!   they are and not by their paths, so that a disk mounted twice is seen
//!   too. The folder that bundled gives an app for its data is not of the
//!   home, and a link that the app makes in it leads through the view as
//!   any other.
//! - **A second name for the file.** `link` refuses a file reached through a
//!   read-only place (ADR 1214). One that is there before the app starts, as
//!   in a copy of the home that shares its files, is another name of the same
//!   file, which the app may write by it. So each such file gets a file of
//!   its own first ([`leave_one_name`]), and the other name keeps the old
//!   one.
//! - **A view of the app's own making.** A copy of its view keeps a locked
//!   place locked, and so does a Linux program's mount namespace; a bind of
//!   a folder takes the locked places in it along, or is refused (ADR 0639).
//!
//! - **`~/app-data` has the app's own data on top.** Where the home has that
//!   folder, the app reads it, and its own data goes on top at its name, to
//!   change. Where the home has none, the name is the view's own, as that of
//!   any folder that something is attached in, so none can be made. A link
//!   there is none that bundled follows.
//!
//! It does not hold what a place names: a script in the home that a launcher
//! runs is a file as any other, as is a shell's start-up file, which the
//! permission's card says. Nor does it hold a place that the person moves
//! somewhere else while the app runs, or a file that some other program,
//! such as an editor, writes under another name in `~/.config` and then
//! renames: the app sees that file until it has its name. A file that could
//! not get one of its own, as on a full disk, keeps its second name, and
//! `bundle` says so as the app starts.
//!
//! If an app cannot write where it should, or starts with "attaching", look
//! at what [`Guarded::within`] gives for the home. The boot test
//! `desktop-files` tries each way round.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

use actions::boxes::{HIDDEN, STARTS};
use launchers::own;
use launchers::trusted::{APP_DATA, DESKTOP_STATE, WINDOWS_STATE};

use super::run::{Given, SHARED, VOLUMES};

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

/// What the desktop runs or goes by, below a home: all of
/// [`launchers::trusted`], and [`NOTES`].
const PLACES: [(&str, Kind); 6] = [
    (settings_file::desktop::PERSONAL, Kind::Settings),
    (settings_file::windows::PERSONAL, Kind::Settings),
    (own::PERSONAL, Kind::Folder),
    (DESKTOP_STATE, Kind::Folder),
    (WINDOWS_STATE, Kind::Folder),
    (NOTES, Kind::Folder),
];

/// The folder of [`settings_file::lately`]'s notes. An app that wrote one
/// would choose what Put back sets, a key that starts a program among it, and
/// who is said to have changed what.
const NOTES: &str = ".local/state/settings-file";

/// What nukesh goes by beside [`STARTS`], for a box to read alone: the
/// folders' settings that the person trusts, and settings of git's.
const SHELL_STATE: &str = ".local/state/nukesh";

/// The developer's own key, which signs their apps' updates: hidden from a
/// box beside [`HIDDEN`].
pub(super) const DEVELOPER: &str = ".config/dukovo";

/// What an app finds at a name where the home has nothing it may see: a
/// device that every app has, which reads as an empty file.
pub const NOTHING: &str = "/devices/null";

/// How many links are followed on the way to a place, which is how many the
/// kernel follows.
const LINKS_MOST: usize = 40;

/// How a view shows a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum How {
    /// Attached, to read alone, with nothing on top of anything in it.
    Alone,
    /// To read alone, under the view's own folder: the app's own data goes on
    /// top of `~/app-data`.
    Under,
    /// A folder on the way to a place: it goes under the view's own folder, to
    /// change, and what is in it on top.
    Way,
}

impl How {
    /// Whether it goes under the view's own folder.
    #[must_use]
    pub fn is_under(self) -> bool {
        self != How::Alone
    }

    /// Whether it is on the way to a place, and the app writes the other names
    /// in it.
    #[must_use]
    pub fn is_way(self) -> bool {
        self == How::Way
    }
}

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
    how: How,
}

/// What goes into an app's view on top of a folder that it may change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// Where in the view.
    pub at: String,
    /// The real path of what is there, or [`NOTHING`].
    pub from: String,
    pub how: How,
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

/// Gives each file of the places in `home` that has a second name (a hard
/// link) a file of its own, so that an app does not write it by the other
/// name. Returns why one could not get it, each in words for the person: such
/// a file stops no app.
#[must_use]
pub fn leave_one_name(home: &str) -> Vec<String> {
    let mut failed = Vec::new();
    for (place, kind) in PLACES {
        let place = joined(home, place);
        if kind == Kind::Settings {
            failed.extend(settings_file::leave_one_name(Path::new(&place)).err());
            continue;
        }
        let Ok(entries) = fs::read_dir(&place) else { continue };
        // As many as a reader of the launchers looks at.
        for entry in entries.take(own::NAMES_MAX).filter_map(Result::ok) {
            let path = entry.path();
            if let Err(why) = one_name(&place, &path) {
                failed.push(format!("{}: {why}", path.display()));
            }
        }
    }
    failed
}

/// Gives the file at `path`, which is in the place `folder`, a file of its
/// own if it has a second name.
fn one_name(folder: &str, path: &Path) -> io::Result<()> {
    // Where a link leads: the link stays.
    let Ok(file) = fs::canonicalize(path) else { return Ok(()) };
    let found = fs::metadata(&file)?;
    if !found.is_file() || found.nlink() < 2 {
        return Ok(());
    }
    let Some(text) = settings_file::read_within(&file, settings_file::FILE_MOST)? else {
        return Ok(());
    };
    // Written in the place, which no app may change, and not beside a file
    // that a link leads to: an app that runs could open it there. Its name
    // starts with a dot, so that no reader takes it for one of the place's.
    let new = Path::new(folder).join(format!(".own.{}", std::process::id()));
    // One of this name is what a run that was cut left.
    let _ = fs::remove_file(&new);
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&new)
        .and_then(|mut opened| {
            opened.write_all(text.as_bytes())?;
            opened.set_permissions(found.permissions())?;
            opened.sync_all()
        })
        .and_then(|()| {
            // One that Settings has written meanwhile is a new file already.
            let now = fs::metadata(&file)?;
            if now.ino() == found.ino() { fs::rename(&new, &file) } else { fs::remove_file(&new) }
        });
    if written.is_err() {
        // The failure is returned, and the old file is whole.
        let _ = fs::remove_file(&new);
    }
    written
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

/// What a run finds where a place, or a folder on the way to one, is at the
/// real path `from`, and how, where a run that may change all of it is shown it
/// as `how`: what is there only as far as the run is given it. `given` is each
/// folder of the person's that the run has, by its real path, with whether it
/// may change it.
fn as_given(from: String, how: How, given: &[(String, bool)]) -> (String, How) {
    let holding = |(folder, _): &&(String, bool)| *folder == from || is_in(&from, folder);
    let writes: Vec<bool> = given.iter().filter(holding).map(|(_, write)| *write).collect();
    if writes.is_empty() {
        return (NOTHING.into(), How::Alone);
    }
    let how = if how.is_way() && !writes.contains(&true) { How::Alone } else { how };
    (from, how)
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

    /// The places in `home`, as they are now, for an app whose own data goes
    /// into `~/app-data`.
    #[must_use]
    pub fn of(home: &str) -> Guarded {
        let mut guarded = Guarded::of_desktop(home);
        let Some(home) = real(home) else { return guarded };
        let data = joined(&home, APP_DATA);
        if fs::symlink_metadata(&data).is_ok_and(|found| found.is_dir()) {
            let (folder, path) = (home, data.clone());
            guarded.places.push(Place { folder, path, from: data, how: How::Under });
        }
        guarded
    }

    /// What the desktop runs or goes by in `home`.
    fn of_desktop(home: &str) -> Guarded {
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

    /// The places in `home` for a box (ADR 1311), which has no data there:
    /// these, what a shell and git go by, to read alone, and keys and the boxes ([`HIDDEN`],
    /// [`DEVELOPER`]), of which the box finds nothing.
    #[must_use]
    pub fn of_box(home: &str) -> Guarded {
        let mut guarded = Guarded::of_desktop(home);
        let Some(home) = real(home) else { return guarded };
        for place in STARTS.into_iter().chain([SHELL_STATE, APP_DATA]) {
            guarded.follow(&home, place, Kind::Linked);
        }
        for place in HIDDEN.into_iter().chain([DEVELOPER]) {
            let before = guarded.places.len();
            guarded.follow(&home, place, Kind::Linked);
            for found in guarded.places[before..].iter_mut().filter(|found| !found.how.is_way()) {
                found.from = NOTHING.into();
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

    /// What a writer of the settings file `name` of `within` has beside it:
    /// the folder that a new version is written in, and the lock's file.
    fn written_beside(&mut self, folder: &str, within: &str, name: &str, kind: Kind) {
        if kind == Kind::Settings {
            self.nothing(folder, joined(within, &settings_file::written_in(name)));
            self.nothing(folder, joined(within, &settings_file::locked_by(name)));
        }
    }

    /// The folder `from` at `path`, on the way to a place: nothing if the
    /// person may not look into it, as for [`Guarded::to_read`].
    fn way(&mut self, folder: &str, path: String, from: String) {
        if sysapi::fs::check_access(Path::new(&from), libc::R_OK | libc::X_OK).is_err() {
            return self.nothing(folder, path);
        }
        self.places.push(Place { folder: folder.into(), path, from, how: How::Way });
    }

    fn nothing(&mut self, folder: &str, path: String) {
        let from = NOTHING.into();
        self.places.push(Place { folder: folder.into(), path, from, how: How::Alone });
    }

    /// `from` at `path`, to read alone: nothing if the person may not read
    /// it, as it cannot be opened for the view.
    fn read_alone(&mut self, folder: &str, path: String, from: String) {
        if sysapi::fs::check_access(Path::new(&from), libc::R_OK).is_err() {
            return self.nothing(folder, path);
        }
        self.places.push(Place { folder: folder.into(), path, from, how: How::Alone });
    }

    /// The places that the folder `root` is, or is in, by whatever path.
    fn over(&self, root: &str) -> impl Iterator<Item = &Place> {
        let its = identity(root).zip(real(root));
        self.places.iter().filter(move |place| {
            let is_it = |(folder, path): &((u64, u64), String)| {
                identity(&place.path) == Some(*folder) || is_in(path, &place.path)
            };
            !place.how.is_way() && its.as_ref().is_some_and(is_it)
        })
    }

    /// Whether the folder `root` is, or is in, one that a box finds nothing
    /// of.
    #[must_use]
    pub fn hides(&self, root: &str) -> bool {
        self.over(root).any(|place| place.from == NOTHING)
    }

    /// What goes on top of the folder `root`, which an app may change and
    /// finds at its path, outer places first: nothing for one that none of
    /// the places is in. `root` itself, to read alone, when it is one of the
    /// places or in one. `given` is every folder of the person's that the app
    /// has, `root` among them, with whether it may change it: a link that
    /// leads to none of them has [`NOTHING`] in its place.
    #[must_use]
    pub fn within(&self, root: &str, given: &[(String, bool)]) -> Vec<Shown> {
        if self.places.is_empty() {
            return Vec::new();
        }
        let (Some(folder), Some(path)) = (identity(root), real(root)) else { return Vec::new() };
        if self.over(root).next().is_some() {
            return vec![Shown { at: root.into(), from: path, how: How::Alone }];
        }
        // By depth and path, what is read alone before a folder on the way.
        let mut found: BTreeMap<(usize, String, How), String> = BTreeMap::new();
        for place in &self.places {
            let mut above = place.folder.as_str();
            loop {
                if identity(if above.is_empty() { "/" } else { above }) == Some(folder) {
                    let rest = place.path[above.len()..].trim_start_matches('/');
                    let at = joined(root, rest);
                    found.insert((at.matches('/').count(), at, place.how), place.from.clone());
                    break;
                }
                if above.is_empty() {
                    break;
                }
                above = folder_of(above);
            }
        }
        let given: Vec<(String, bool)> =
            given.iter().filter_map(|(folder, write)| Some((real(folder)?, *write))).collect();
        let mut shown: Vec<Shown> = Vec::new();
        for ((_, at, how), from) in found {
            // Nothing goes beneath what is attached, which holds all of it.
            let held = |over: &Shown| over.at == at || (!over.how.is_way() && is_in(&at, &over.at));
            if !shown.iter().any(held) {
                let (from, how) = as_given(from, how, &given);
                shown.push(Shown { at, from, how });
            }
        }
        shown
    }

    /// Whether the folder `is` at the real path `path` is one of the places, is
    /// in one, or has one in it: by its path and by which folder it is, so that
    /// another which is at the path as this looks says nothing for it.
    #[must_use]
    pub fn meets(&self, path: &str, is: (u64, u64)) -> bool {
        let is_it =
            |at: &str| at == path || identity(if at.is_empty() { "/" } else { at }) == Some(is);
        self.places.iter().any(|place| {
            let mut above = std::iter::successors(Some(place.folder.as_str()), |above| {
                (!above.is_empty()).then(|| folder_of(above))
            });
            let is_in_one =
                || !place.how.is_way() && (is_it(&place.path) || is_in(path, &place.path));
            above.any(is_it) || is_in_one()
        })
    }

    /// Whether an app that may change the folder `root` has the file at the
    /// real path `path` in it to read alone.
    #[must_use]
    pub fn reads_alone(&self, root: &str, path: &str) -> bool {
        let shown = self.within(root, &[(root.into(), true)]);
        let alone = |place: &Shown| !place.how.is_way();
        shown.iter().any(|place| alone(place) && (place.at == path || is_in(path, &place.at)))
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
        .iter()
        .cloned()
        .map(|(path, write)| {
            let shown = if write { guarded.within(&path, &folders) } else { Vec::new() };
            // One that is a place itself is read, with nothing on top.
            let whole = shown.first().is_some_and(|first| first.at == path);
            Laid { write: write && !whole, shown: if whole { Vec::new() } else { shown }, path }
        })
        .collect()
}

#[cfg(test)]
mod tests;
