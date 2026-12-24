// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the snapshots of what a path names are.
//!
//! A place is a Btrfs subvolume. Its snapshots are in its filesystem's
//! subvolume `@snapshots`, in a folder named after the place, and those of
//! the computer's own disk are read at `/snapshots` (ADR 0461).

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

use sysapi::mounts::{Mount, mounts};
use sysapi::subvolume::{self, Subvolume, is_top};

use crate::Settings;

/// Where the snapshots of the computer's own disk are read.
pub const SHOWN: &str = "/snapshots";

/// The subvolume of snapshots at the top of each filesystem.
pub const SNAPSHOTS: &str = "@snapshots";

/// The ID of the top of a Btrfs filesystem.
pub const TOP_ID: u64 = 5;

/// A snapshot of a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// Its name: the time it was made, or the one it was given.
    pub name: String,
    /// When it was made, in seconds since 1970.
    pub made: i64,
    /// The folder that shows the place as it was.
    pub folder: PathBuf,
}

/// How often the snap service makes a snapshot of a place in which
/// something changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Often {
    /// Each hour.
    Hourly,
    /// Each day.
    Daily,
}

/// The snapshots that may have an earlier version of what one path names.
#[derive(Clone, Debug)]
pub struct Earlier {
    /// The top folder of the place, as `/users`.
    top: PathBuf,
    /// The path from there.
    inner: PathBuf,
    /// The place's snapshots, newest first.
    snapshots: Vec<Snapshot>,
}

impl Earlier {
    /// Of `path`, which need not be there anymore. `None` where no snapshots
    /// can be made of: a drive that is not Btrfs, or one whose snapshots
    /// cannot be seen from here.
    ///
    /// # Errors
    ///
    /// What the system says when the place or its snapshots cannot be read.
    pub fn of(path: &Path) -> io::Result<Option<Earlier>> {
        let real = real(path)?;
        #[cfg(feature = "testing")]
        if let Some(earlier) = crate::testing::find(&real) {
            return Ok(Some(earlier));
        }
        let Some((top, place)) = place_of(&real)? else { return Ok(None) };
        let Some(folder) = snapshots_of_disk(&real, &top, &mounts()?, is_whole) else {
            return Ok(None);
        };
        let inner = real.strip_prefix(&top).unwrap_or(Path::new("")).to_path_buf();
        Ok(Some(Earlier::new(top, inner, snapshots_in(&folder.join(folder_name(&place)))?)))
    }

    /// Of the path `inner` of the place at `top`, which has `snapshots`.
    #[must_use]
    pub fn new(top: PathBuf, inner: PathBuf, mut snapshots: Vec<Snapshot>) -> Earlier {
        snapshots.sort_by(|a, b| (b.made, &b.name).cmp(&(a.made, &a.name)));
        Earlier { top, inner, snapshots }
    }

    /// The top folder of the place.
    #[must_use]
    pub fn top(&self) -> &Path {
        &self.top
    }

    /// The path from there.
    #[must_use]
    pub fn inner(&self) -> &Path {
        &self.inner
    }

    /// The path itself, as it is now.
    #[must_use]
    pub fn now(&self) -> PathBuf {
        joined(&self.top, &self.inner)
    }

    /// The place's snapshots, newest first, whether or not the path is in
    /// them.
    #[must_use]
    pub fn snapshots(&self) -> &[Snapshot] {
        &self.snapshots
    }

    /// How often snapshots of the place are made, by the settings; `None`
    /// if none are but those that somebody makes by hand.
    #[must_use]
    pub fn often(&self, settings: &Settings) -> Option<Often> {
        let is_named = settings.places.iter().any(|place| Path::new(place) == self.top);
        let often = if settings.rule.hourly > 0 { Often::Hourly } else { Often::Daily };
        is_named.then_some(often)
    }

    /// The path in `snapshot`, with what the system says of it; `None` if it
    /// was not there then, or not for this person to see.
    ///
    /// # Errors
    ///
    /// What the system says when it cannot be told.
    pub fn at(&self, snapshot: &Snapshot) -> io::Result<Option<(PathBuf, fs::Metadata)>> {
        let mut path = snapshot.folder.clone();
        let mut there = look(&path)?;
        for part in self.inner.components() {
            // Only a folder goes on: a link would lead out of the snapshot.
            if !there.is_some_and(|there| there.is_dir()) {
                return Ok(None);
            }
            path.push(part);
            there = look(&path)?;
        }
        Ok(there.map(|there| (path, there)))
    }

    /// What `path`, which is in a snapshot of this place, is called in the
    /// place itself.
    #[must_use]
    pub fn live(&self, path: &Path) -> Option<PathBuf> {
        let inner =
            self.snapshots.iter().find_map(|snapshot| path.strip_prefix(&snapshot.folder).ok())?;
        Some(joined(&self.top, inner))
    }
}

/// `inner` beneath `top`, with no slash at the end when it is empty.
fn joined(top: &Path, inner: &Path) -> PathBuf {
    if inner.as_os_str().is_empty() { top.to_path_buf() } else { top.join(inner) }
}

/// What the system says of `path` itself, a link too; `None` if it is not
/// there or not for this person to see.
fn look(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(there) => Ok(Some(there)),
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::PermissionDenied
            ) =>
        {
            Ok(None)
        }
        Err(err) => Err(err),
    }
}

/// The top folder of the subvolume that holds `path`, a real path that need
/// not be there, and what Btrfs knows of it; `None` if no folder on the way
/// is on Btrfs.
fn place_of(path: &Path) -> io::Result<Option<(PathBuf, Subvolume)>> {
    for top in path.ancestors().filter(|top| is_top(top)) {
        if let Some(place) = subvolume::holding(File::open(top)?)? {
            return Ok(Some((top.to_path_buf(), place)));
        }
    }
    Ok(None)
}

/// `path` with the links followed on the way to its last part, as far as it
/// is there.
fn real(path: &Path) -> io::Result<PathBuf> {
    let mut rest: Vec<Component> = path.components().collect();
    let mut gone = Vec::new();
    // The last part is taken as it is, but for the root, which has none.
    if let Some(name @ Component::Normal(_)) = rest.last().copied() {
        rest.pop();
        gone.push(name);
    }
    loop {
        match fs::canonicalize(rest.iter().collect::<PathBuf>()) {
            Ok(real) => return Ok(gone.iter().rev().fold(real, |at, name| at.join(name))),
            Err(err) if err.kind() == ErrorKind::NotFound && rest.len() > 1 => {
                gone.extend(rest.pop());
            }
            Err(err) => return Err(err),
        }
    }
}

/// The name of a subvolume's folder in `@snapshots`: its own, without a
/// leading `@`; `top` for the top of a filesystem.
#[must_use]
pub fn folder_name(place: &Subvolume) -> &str {
    if place.id == TOP_ID || place.name.is_empty() {
        return "top";
    }
    place.name.strip_prefix('@').unwrap_or(&place.name)
}

/// Whether the folder `at` is the top of a whole Btrfs filesystem.
fn is_whole(at: &Path) -> bool {
    let holding = File::open(at).and_then(subvolume::holding);
    holding.ok().flatten().is_some_and(|place| place.id == TOP_ID)
}

/// Where the snapshots of the disk that holds `path` are read, by `mounts`:
/// at [`SHOWN`] for the computer's own, and beneath the disk's top folder
/// for another, which is a mount that `is_whole`. `None` if they cannot be
/// seen, or if `top`, the subvolume found for `path`, is on another disk:
/// then the disk of `path` has none.
fn snapshots_of_disk(
    path: &Path,
    top: &Path,
    mounts: &[Mount],
    is_whole: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let disk = |path: &Path| {
        let holding = mounts.iter().filter(|mount| path.starts_with(&mount.path));
        holding.max_by_key(|mount| Path::new(&mount.path).components().count())
    };
    let source = &disk(path)?.source;
    if disk(top)?.source != *source {
        return None;
    }
    let of_disk = || mounts.iter().filter(|mount| mount.source == *source);
    if of_disk().any(|mount| mount.path == SHOWN) {
        return Some(PathBuf::from(SHOWN));
    }
    let whole = of_disk().map(|mount| Path::new(&mount.path)).find(|at| is_whole(at))?;
    Some(whole.join(SNAPSHOTS))
}

/// The snapshots in `folder`; none when there is no such folder yet.
fn snapshots_in(folder: &Path) -> io::Result<Vec<Snapshot>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry?;
        let (name, folder) = (entry.file_name(), entry.path());
        let Some(name) = name.to_str().filter(|_| is_top(&folder)) else { continue };
        // One that is removed at this moment is no longer one.
        let Ok(file) = File::open(&folder) else { continue };
        // One whose time the disk does not know has no place among the rest.
        if let Some(snapshot) = subvolume::holding(file)?.filter(|there| there.made != 0) {
            let made = i64::try_from(snapshot.made / 1_000_000_000).unwrap_or(i64::MAX);
            found.push(Snapshot { name: name.to_string(), made, folder });
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::scratch::Scratch;

    fn mount(source: &str, path: &str) -> Mount {
        Mount {
            source: source.into(),
            path: path.into(),
            kind: "btrfs".into(),
            read_only: false,
            label: None,
            owner: None,
            unwritten: false,
        }
    }

    #[test]
    fn the_disks_snapshots_are_in_snapshots_or_beneath_its_own_top() {
        let mounts = [
            mount("vda3", "/"),
            mount("vda3", "/users"),
            mount("vda3", "/snapshots"),
            mount("sdb1", "/volumes/Photos"),
            mount("sdc1", "/volumes/part"),
            mount("sdd1", "/volumes/STICK"),
        ];
        let whole = |at: &Path| at == Path::new("/volumes/Photos");
        let of = |path: &str, top: &str| {
            snapshots_of_disk(Path::new(path), Path::new(top), &mounts, whole)
        };
        assert_eq!(of("/users/dana/a", "/users"), Some("/snapshots".into()));
        assert_eq!(of("/system/settings", "/system/settings"), Some("/snapshots".into()));
        let photos = of("/volumes/Photos/@old/a", "/volumes/Photos/@old");
        assert_eq!(photos, Some("/volumes/Photos/@snapshots".into()));
        // Of this disk only a part is there, without its snapshots.
        assert_eq!(of("/volumes/part/a", "/volumes/part"), None);
        // A drive that is not Btrfs is not in the place around it.
        assert_eq!(of("/volumes/STICK/a", "/"), None);
    }

    #[test]
    fn a_place_names_the_folder_of_its_snapshots() {
        let named = |id, name: &str| Subvolume { id, name: name.into(), ..Subvolume::default() };
        assert_eq!(folder_name(&named(257, "@users")), "users");
        assert_eq!(folder_name(&named(300, "data")), "data");
        assert_eq!(folder_name(&named(TOP_ID, "")), "top");
    }

    #[test]
    fn a_place_says_how_often_it_is_copied() {
        let of = |top: &str, settings: &str| {
            let earlier = Earlier::new(top.into(), "a".into(), Vec::new());
            earlier.often(&Settings::parse(settings).unwrap())
        };
        assert_eq!(of("/users", ""), Some(Often::Hourly));
        assert_eq!(of("/users", "hourly = 0"), Some(Often::Daily));
        assert_eq!(of("/users", "places = []"), None);
        assert_eq!(of("/", ""), None);
    }

    #[test]
    fn links_are_followed_on_the_way_and_not_at_the_end() {
        let scratch = Scratch::new("links");
        scratch.write("real/a", "", 10);
        symlink("real", scratch.now("way")).unwrap();
        symlink("a", scratch.now("real/link")).unwrap();
        let of = |path: &str| real(&scratch.now(path)).unwrap();
        assert_eq!(of("way/a"), scratch.now("real/a"));
        assert_eq!(of("way/link"), scratch.now("real/link"));
        assert_eq!(of("way"), scratch.now("way"));
        assert_eq!(of("way/gone/deeper/b"), scratch.now("real/gone/deeper/b"));
        assert_eq!(real(Path::new("/")).unwrap(), Path::new("/"));
    }

    #[test]
    fn a_link_on_the_way_is_not_followed_in_a_snapshot() {
        let mut scratch = Scratch::new("out");
        scratch.write("papers/a", "a", 10);
        symlink(scratch.now("papers"), scratch.now("linked")).unwrap();
        let folder = scratch.snapshot(5).folder.clone();
        let of = |inner: &str| {
            let earlier = scratch.earlier(inner);
            let there = earlier.at(&earlier.snapshots()[0]).unwrap();
            there.map(|(path, there)| (path, there.is_symlink()))
        };
        assert_eq!(of("papers/a"), Some((folder.join("papers/a"), false)));
        assert_eq!(of("linked"), Some((folder.join("linked"), true)));
        assert_eq!(of("linked/a"), None);
        assert_eq!(of("papers/a/b"), None);
        assert_eq!(of("gone"), None);
        assert_eq!(of(""), Some((folder.clone(), false)));
    }

    #[test]
    fn a_path_in_a_snapshot_is_told_back_to_the_place() {
        let snapshot = |name: &str, made| Snapshot {
            name: name.into(),
            made,
            folder: Path::new("/snapshots/users").join(name),
        };
        let all = vec![snapshot("old", 1), snapshot("new", 9), snapshot("mid", 5)];
        let earlier = Earlier::new("/users".into(), "alice/papers".into(), all);
        let names: Vec<&str> = earlier.snapshots().iter().map(|one| one.name.as_str()).collect();
        assert_eq!(names, ["new", "mid", "old"]);
        assert_eq!(earlier.now(), Path::new("/users/alice/papers"));
        let live = |path: &str| earlier.live(Path::new(path));
        assert_eq!(live("/snapshots/users/mid/alice/b"), Some("/users/alice/b".into()));
        assert_eq!(live("/snapshots/users/old"), Some("/users".into()));
        assert_eq!(live("/snapshots/shared/old/b"), None);
    }
}
