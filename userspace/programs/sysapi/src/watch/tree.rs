// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Watching a folder with all that is in it.
//!
//! inotify watches one folder at a time, so a [`WatchTree`] has one watch
//! for each folder: it adds those that are new, lists each once its watch is
//! set, so that what came in between is told too, and forgets those that are
//! gone. It never follows a symbolic link, stays on one file system, and
//! gathers what changes, so that many changes to one file are told once.
//!
//! When a change is not told: `take_in` reads the kernel's events, and
//! `add` and `watch_folder` give the folders their watches. A folder that
//! has none is in `unwatched`, and is told as [`TreeChange::Unwatched`].

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fmt;
use std::fs;
use std::io;
use std::ops::Bound;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{
    Changed, IN_DONT_FOLLOW, IN_ONLYDIR, OF_FOLDER, OF_ITS_FILES, TreeChange, Watch, Watched,
};

#[cfg(feature = "tokio")]
mod waiting;

#[cfg(feature = "tokio")]
pub use waiting::AsyncWatchTree;

/// How long nothing may change before what was gathered is told.
pub const QUIET: Duration = Duration::from_millis(100);

/// The longest a change waits to be told while others keep coming.
pub const LONGEST: Duration = Duration::from_secs(1);

/// The most paths told at once. Past it the whole folder is to be looked at
/// again, which is less work than as many single looks.
const TOLD_MAX: usize = 10_000;

/// What is told of each folder: the names in it and, at once, what is written
/// to its files, also to one that stays open for long. A link in the place of
/// a folder is none.
const OF_TREE: u32 = OF_FOLDER | OF_ITS_FILES | IN_ONLYDIR | IN_DONT_FOLLOW;

/// What says which files and folders are left out, by their path within the
/// folder watched.
type LeaveOut = Box<dyn Fn(&Path) -> bool + Send>;

/// A folder watched with all that is in it.
///
/// Wait until its descriptor can be read, or for [`WatchTree::due_in`] if
/// that is sooner, then call [`WatchTree::changes`].
pub struct WatchTree {
    watch: Watch,
    root: PathBuf,
    /// The file system the folder is on.
    device: u64,
    leave_out: LeaveOut,
    /// The folders watched, by their paths within `root`.
    folders: BTreeMap<PathBuf, Watched>,
    paths: HashMap<Watched, PathBuf>,
    /// The folders above `root`, watched for their own moves alone: a new
    /// name of one leads `root` elsewhere, of which `root` says nothing.
    above: Vec<Watched>,
    /// The folders that have no watch. What is in one of them is not here.
    unwatched: BTreeMap<PathBuf, Lack>,
    /// The most folders watched, which tests make small.
    most: usize,
    gathered: BTreeSet<TreeChange>,
    /// When the first and the last of what is gathered came.
    came: Option<(Instant, Instant)>,
}

/// How folders are walked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Walk {
    /// All of them are listed. What is in them is not told one by one, as
    /// who watches reads the whole folder anyway.
    Whole,
    /// A name was made or changed: only the folders that are new under it
    /// are listed, and what is in them is told.
    Below,
}

/// Why a folder has no watch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lack {
    /// The system has no room for one more. It is tried again.
    Room,
    /// It may not be read, or it is there under another path as well. A
    /// change of its rights is told by the folder above, and then it is tried
    /// again.
    Access,
}

/// What became of a try to watch a folder.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Watching {
    New,
    /// It was watched under another path.
    Moved,
    Already,
    /// It is no folder to watch, or it cannot be watched.
    Not,
}

impl WatchTree {
    /// Watches the folder at `root` and the folders in it, but for the files
    /// and folders whose paths within `root` `leave_out` is true of: nothing
    /// is told of those, and nothing in them is watched. `root` itself may
    /// be a symbolic link to a folder. It lists the whole tree before it
    /// returns.
    ///
    /// # Errors
    ///
    /// When `root` is no folder or cannot be watched, or no descriptor is
    /// free.
    pub fn new(
        root: &Path,
        leave_out: impl Fn(&Path) -> bool + Send + 'static,
    ) -> io::Result<WatchTree> {
        WatchTree::at_most(root, leave_out, usize::MAX)
    }

    fn at_most(
        root: &Path,
        leave_out: impl Fn(&Path) -> bool + Send + 'static,
        most: usize,
    ) -> io::Result<WatchTree> {
        let root = fs::canonicalize(root)?;
        let watch = Watch::new()?;
        // The root's watch is taken here, for its error.
        let watched = watch.add(&root, OF_TREE)?;
        let device = fs::symlink_metadata(&root)?.dev();
        let mut tree = WatchTree {
            watch,
            root,
            device,
            leave_out: Box::new(leave_out),
            folders: BTreeMap::from([(PathBuf::new(), watched)]),
            paths: HashMap::from([(watched, PathBuf::new())]),
            above: Vec::new(),
            unwatched: BTreeMap::new(),
            most,
            gathered: BTreeSet::new(),
            came: None,
        };
        tree.watch_above();
        tree.add(PathBuf::new(), Walk::Whole);
        Ok(tree)
    }

    /// How many folders are watched now.
    pub fn watched(&self) -> usize {
        self.folders.len()
    }

    /// How long until what is gathered is to be told, [`None`] while nothing
    /// is.
    pub fn due_in(&self) -> Option<Duration> {
        let (first, last) = self.came?;
        Some((last + QUIET).min(first + LONGEST).saturating_duration_since(Instant::now()))
    }

    /// Takes in what the kernel says, and gives what changed once it has
    /// been quiet for [`QUIET`], or [`LONGEST`] after the first change, each
    /// once and in the order of the paths; before that, nothing. Never waits
    /// for a change. It reads folders, so the thread is not one that draws.
    ///
    /// # Errors
    ///
    /// What reading the watch fails with.
    pub fn changes(&mut self) -> io::Result<Vec<TreeChange>> {
        self.take_in()?;
        if self.due_in() != Some(Duration::ZERO) {
            return Ok(Vec::new());
        }
        self.came = None;
        Ok(std::mem::take(&mut self.gathered).into_iter().collect())
    }

    /// Keeps `change` until it is time to tell it.
    fn gather(&mut self, change: TreeChange) {
        let now = Instant::now();
        self.came = Some((self.came.map_or(now, |(first, _)| first), now));
        let whole = TreeChange::Again(PathBuf::new());
        if matches!(change, TreeChange::Path(_)) {
            if self.gathered.contains(&whole) {
                return;
            }
            if self.gathered.len() >= TOLD_MAX {
                self.gathered.retain(|other| !matches!(other, TreeChange::Path(_)));
                self.gathered.insert(whole);
                return;
            }
        }
        self.gathered.insert(change);
    }

    /// Reads the events there are.
    fn take_in(&mut self) -> io::Result<()> {
        let events = self.watch.changes()?;
        if events.is_empty() {
            return Ok(());
        }
        // Folders that are there come first, so that one moved within the
        // tree keeps its watches: its old name is looked at after.
        for event in &events {
            if let Changed::Of(watched, Some(name)) = event
                && let Some(folder) = self.paths.get(watched)
            {
                let path = folder.join(name);
                if !(self.leave_out)(&path) {
                    // It may be another folder than the one that had no watch,
                    // and is told anew if it has none either.
                    let had_none = self.unwatched.remove(&path).is_some();
                    self.add(path.clone(), Walk::Below);
                    if had_none && self.folders.contains_key(&path) {
                        self.is_watched(path);
                    }
                }
            }
        }
        for event in events {
            self.take(event);
        }
        self.try_again();
        Ok(())
    }

    /// Gathers what `event` says.
    fn take(&mut self, event: Changed) {
        let (watched, name, ended) = match event {
            Changed::Any => return self.look_over(),
            Changed::Written(watched) => (watched, None, false),
            Changed::Of(watched, name) => (watched, name, false),
            Changed::Ended(watched) => (watched, None, true),
        };
        if self.above.contains(&watched) {
            self.look_at_root();
            return;
        }
        // A watch that was stopped has nothing more to say.
        let Some(folder) = self.paths.get(&watched) else { return };
        let path = match name {
            Some(name) => folder.join(name),
            None => folder.clone(),
        };
        if path.as_os_str().is_empty() {
            if self.look_at_root() {
                self.gather(TreeChange::Path(path));
            }
            return;
        }
        if (self.leave_out)(&path) {
            return;
        }
        // A folder made again under the name has its own watch by now, and
        // this one is no longer in the maps.
        if ended || !self.is_folder(&path) {
            self.unwatched.remove(&path);
            self.forget(&path);
        }
        self.gather(TreeChange::Path(path));
    }

    /// Whether `path` is a folder of the tree's file system, and no link.
    fn is_folder(&self, path: &Path) -> bool {
        fs::symlink_metadata(self.root.join(path))
            .is_ok_and(|found| found.is_dir() && found.dev() == self.device)
    }

    /// Whether the way to `path` is through folders alone. One of them may be
    /// a link by now, which leads to another folder than its event is of.
    fn is_reached(&self, path: &Path) -> bool {
        path.ancestors().skip(1).all(|above| self.is_folder(above))
    }

    /// Something became of the root or of a folder above it: says whether the
    /// root is where it was, and else forgets everything.
    fn look_at_root(&mut self) -> bool {
        let Some(known) = self.folders.get(Path::new("")).copied() else { return false };
        // The same node at the same path keeps its number.
        let is_there = match self.watch.add(&self.root, OF_TREE) {
            Ok(now) if now == known => true,
            Ok(other) => {
                self.watch.stop(other);
                false
            }
            // Its rights were taken. What is watched is still told.
            Err(error) => {
                error.kind() == io::ErrorKind::PermissionDenied && self.is_folder(Path::new(""))
            }
        };
        if is_there {
            self.watch_above();
        } else {
            self.forget(Path::new(""));
            self.unwatched.clear();
            for above in self.above.drain(..) {
                self.watch.stop(above);
            }
            self.gather(TreeChange::Gone);
        }
        is_there
    }

    /// Watches the folders above the root. One that may not be read is passed
    /// over, and its new name is not told.
    fn watch_above(&mut self) {
        let above = self.root.ancestors().skip(1);
        let above = above.filter_map(|folder| self.watch.place(folder).ok()).collect();
        for before in std::mem::replace(&mut self.above, above) {
            if !self.above.contains(&before) {
                self.watch.stop(before);
            }
        }
    }

    /// Events were lost: forgets the folders that are gone, walks the whole
    /// tree for new ones, and says to look again.
    fn look_over(&mut self) {
        if !self.look_at_root() {
            return;
        }
        let gone: Vec<PathBuf> =
            self.folders.keys().filter(|path| !self.is_folder(path)).cloned().collect();
        for path in gone {
            self.forget(&path);
        }
        // Each that has no watch still is told anew.
        self.unwatched.clear();
        self.add(PathBuf::new(), Walk::Whole);
        self.gather(TreeChange::Again(PathBuf::new()));
    }

    /// Watches the folder at `top`, if it is one, and those in it that
    /// have no watch yet. Listing comes after each watch is set.
    fn add(&mut self, top: PathBuf, walk: Walk) {
        if !self.is_reached(&top) {
            return;
        }
        // By breadth, so that the folders near the top get the watches
        // there are.
        let mut next = VecDeque::from([(top, walk == Walk::Whole)]);
        while let Some((folder, mut deep)) = next.pop_front() {
            let root = folder.as_os_str().is_empty();
            let watching = if root { Watching::Already } else { self.watch_folder(&folder) };
            match watching {
                Watching::Not => continue,
                Watching::Already if !deep => continue,
                // A folder made in a folder that was moving may have been
                // looked for under the old name, so all of it is listed.
                Watching::Moved => deep = true,
                Watching::New | Watching::Already => {}
            }
            let entries = match fs::read_dir(self.root.join(&folder)) {
                Ok(entries) => entries,
                // Gone again, which the watch of the folder above tells.
                Err(error) if is_no_folder(&error) => continue,
                Err(_) => {
                    self.cannot(&folder, Lack::Room);
                    continue;
                }
            };
            if self.unwatched.remove(&folder).is_some() {
                self.is_watched(folder.clone());
            }
            for entry in entries {
                let Ok(entry) = entry else {
                    self.gather(TreeChange::Again(folder.clone()));
                    continue;
                };
                let path = folder.join(entry.file_name());
                if (self.leave_out)(&path) {
                    continue;
                }
                if watching == Watching::New && walk == Walk::Below {
                    self.gather(TreeChange::Path(path.clone()));
                }
                // A link to a folder is no folder here.
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    next.push_back((path, deep));
                }
            }
        }
    }

    /// Watches the one folder at `path`, if it is a folder to watch.
    fn watch_folder(&mut self, path: &Path) -> Watching {
        if !self.is_folder(path) {
            return Watching::Not;
        }
        // The kernel gives a node that is watched the number it has.
        let watched = match self.watch.add(&self.root.join(path), OF_TREE) {
            Ok(watched) => watched,
            Err(error) if is_no_folder(&error) => return Watching::Not,
            Err(error) => return self.cannot(path, Lack::of(&error)),
        };
        let old = self.paths.get(&watched).cloned();
        match old {
            Some(old) if old == path => Watching::Already,
            // One folder in two places, as a mount can make it: once is
            // enough, and a circle would have no end.
            Some(old) if self.same_folder(&old, path) => self.cannot(path, Lack::Access),
            Some(old) => {
                self.moved(&old, path);
                Watching::Moved
            }
            None => {
                self.forget(path);
                if self.folders.len() >= self.most {
                    self.watch.stop(watched);
                    return self.cannot(path, Lack::Room);
                }
                self.paths.insert(watched, path.to_path_buf());
                self.folders.insert(path.to_path_buf(), watched);
                Watching::New
            }
        }
    }

    /// The folder at `old` is at `path`, with what is in it.
    fn moved(&mut self, old: &Path, path: &Path) {
        let moved = self.take_out(old);
        self.forget(path);
        let mut left_out: Option<PathBuf> = None;
        for (below, watched) in moved {
            // The part of `below` under `old` goes under `path`.
            let at = match below.strip_prefix(old) {
                Ok(rest) if !rest.as_os_str().is_empty() => path.join(rest),
                _ => path.to_path_buf(),
            };
            // What is in a folder comes after it. One that is left out where
            // it lies now is so with all that is in it.
            if left_out.as_ref().is_none_or(|left_out| !at.starts_with(left_out)) {
                if at == path || !(self.leave_out)(&at) {
                    self.paths.insert(watched, at.clone());
                    self.folders.insert(at, watched);
                    continue;
                }
                left_out = Some(at);
            }
            self.watch.stop(watched);
        }
    }

    /// Whether both paths lead to one folder, neither through a link.
    fn same_folder(&self, one: &Path, other: &Path) -> bool {
        let node = |path: &Path| {
            let found = fs::symlink_metadata(self.root.join(path)).ok()?;
            (found.is_dir() && self.is_reached(path)).then(|| found.ino())
        };
        node(one).is_some_and(|node_of_one| Some(node_of_one) == node(other))
    }

    /// The folder at `path` has no watch for want of `lack`, which is told
    /// once.
    fn cannot(&mut self, path: &Path, lack: Lack) -> Watching {
        let is_known = self.unwatched.contains_key(path);
        // The watch there may be of another folder that was there before.
        if !path.as_os_str().is_empty() {
            self.forget(path);
        }
        self.unwatched.insert(path.to_path_buf(), lack);
        if !is_known {
            self.gather(TreeChange::Unwatched(path.to_path_buf()));
        }
        Watching::Not
    }

    /// The folder at `path`, which was told as unwatched, has a watch.
    fn is_watched(&mut self, path: PathBuf) {
        self.gathered.remove(&TreeChange::Unwatched(path.clone()));
        self.gather(TreeChange::Again(path));
    }

    /// Takes the folders at and below `path` out of the maps, with their
    /// watches kept. Whether the one at `path` has none is for the caller to
    /// say.
    fn take_out(&mut self, path: &Path) -> Vec<(PathBuf, Watched)> {
        for below in at_and_below(&self.unwatched, path) {
            if below != path {
                self.unwatched.remove(&below);
            }
        }
        let found = at_and_below(&self.folders, path).into_iter();
        found
            .filter_map(|below| {
                let watched = self.folders.remove(&below)?;
                self.paths.remove(&watched);
                Some((below, watched))
            })
            .collect()
    }

    /// Stops the watches at and below `path`.
    fn forget(&mut self, path: &Path) {
        for (_, watched) in self.take_out(path) {
            self.watch.stop(watched);
        }
    }

    /// Tries the folders that had no room, until one has none again. Another
    /// program may have given room back, so each batch of events asks.
    fn try_again(&mut self) {
        let without = |tree: &WatchTree| {
            let mut unwatched = tree.unwatched.iter();
            unwatched.find(|(_, lack)| **lack == Lack::Room).map(|(path, _)| path.clone())
        };
        while let Some(path) = without(self) {
            if self.is_folder(&path) {
                self.add(path.clone(), Walk::Whole);
                if self.unwatched.contains_key(&path) {
                    return;
                }
            } else {
                self.unwatched.remove(&path);
            }
        }
    }
}

impl Lack {
    fn of(error: &io::Error) -> Lack {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::OutOfMemory => Lack::Room,
            _ => Lack::Access,
        }
    }
}

/// Whether `error` says that there is no folder, or no more.
fn is_no_folder(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
}

/// The paths of `map` at and below `path`. Paths order by their parts, so a
/// folder's come after it in one run.
fn at_and_below<V>(map: &BTreeMap<PathBuf, V>, path: &Path) -> Vec<PathBuf> {
    let from = map.range::<Path, _>((Bound::Included(path), Bound::Unbounded));
    from.map(|(below, _)| below).take_while(|below| below.starts_with(path)).cloned().collect()
}

impl fmt::Debug for WatchTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WatchTree")
            .field("root", &self.root)
            .field("watched", &self.folders.len())
            .finish_non_exhaustive()
    }
}

impl AsFd for WatchTree {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.watch.as_fd()
    }
}

impl AsRawFd for WatchTree {
    fn as_raw_fd(&self) -> RawFd {
        self.watch.as_raw_fd()
    }
}

#[cfg(test)]
mod tests;
