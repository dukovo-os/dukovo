// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What folders hold, counted by a thread of low priority.
//!
//! The thread is there while there is something to count, takes the folders
//! on the screen first, and ends when it has none. It counts each file with
//! several names once, follows no link, and leaves out what another drive
//! or the kernel shows in a folder
//! ([`Mounts::apart_in`](crate::drives::Mounts::apart_in)).

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::Metadata;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use futures_core::Stream;
use libc::mode_t;
use sysapi::dir::Dir;
use sysapi::process::{Who, set_priority};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::item::{Inside, What};
use super::line::Errand;
use super::looking::what;
use super::news::Told;
use crate::drives::Mounts;
use crate::names::Name;

/// The nice value of the thread: anything a person waits for goes first.
const NICE: i32 = 10;
/// How often the window is told of the folders that were counted.
const TELL_EVERY: Duration = Duration::from_millis(100);
/// How often [`inside`] says how far it is.
const SAY_EVERY: Duration = Duration::from_millis(250);
/// How many folders deep a count goes. Each holds a descriptor.
const DEEPEST: usize = 100;
/// How many files are counted between two looks at whether the count is
/// still wanted.
const LOOK_EVERY: u64 = 256;

/// The folders to count, as the thread that reads the folder has it.
pub(super) struct Counter {
    /// The folder they are in.
    path: String,
    errand: Arc<Errand>,
    /// Whether the window wants them counted.
    on: bool,
    /// Whether they may be: not on another computer.
    allowed: bool,
    queue: Arc<Mutex<Queue>>,
}

#[derive(Default)]
struct Queue {
    names: HashSet<Name>,
    /// The rows on the screen, which are counted first.
    seen: Arc<[Name]>,
    /// Whether a thread works on it.
    runs: bool,
    /// Counts how often everything was given up.
    round: u64,
}

fn locked(queue: &Mutex<Queue>) -> MutexGuard<'_, Queue> {
    // What a thread that panicked left is whole: no change is in two steps.
    queue.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Counter {
    pub(super) fn new(errand: &Arc<Errand>, path: &str) -> Counter {
        let (path, errand) = (path.to_owned(), Arc::clone(errand));
        Counter { path, errand, on: false, allowed: false, queue: Arc::default() }
    }

    /// Whether the folder is one whose folders may be counted.
    pub(super) fn allow(&mut self, allowed: bool) {
        self.allowed = allowed;
    }

    /// Turns the count on or off, and says whether it begins now.
    pub(super) fn turn(&mut self, on: bool) -> bool {
        let begins = on && !self.on;
        self.on = on;
        if !on {
            self.clear();
        }
        begins
    }

    /// Notes the rows on the screen.
    pub(super) fn see(&self, seen: &Arc<[Name]>) {
        locked(&self.queue).seen = Arc::clone(seen);
    }

    /// Gives up every count.
    pub(super) fn clear(&self) {
        let mut queue = locked(&self.queue);
        queue.names.clear();
        queue.round += 1;
    }

    /// The folder `name` is there no longer.
    pub(super) fn leave_out(&self, name: &Name) {
        locked(&self.queue).names.remove(name);
    }

    /// Counts the folders `names`, if that is wanted.
    pub(super) fn count(&self, names: Vec<Name>) {
        if !self.on || !self.allowed || names.is_empty() {
            return;
        }
        let mut queue = locked(&self.queue);
        queue.names.extend(names);
        if queue.runs {
            return;
        }
        let work = Work {
            path: self.path.clone(),
            errand: Arc::clone(&self.errand),
            queue: Arc::clone(&self.queue),
        };
        let thread = std::thread::Builder::new().name("folder-sizes".to_owned());
        // Without a thread the rows show a dash, as while counting.
        queue.runs = thread.spawn(move || work.run()).is_ok();
    }
}

/// What the thread works with.
struct Work {
    path: String,
    errand: Arc<Errand>,
    queue: Arc<Mutex<Queue>>,
}

impl Work {
    fn run(&self) {
        // At the usual priority it is only less polite.
        let _ = set_priority(Who::Process(0), NICE);
        let apart = Mounts::now().apart_in(&self.path);
        let mut found = Vec::new();
        let mut told = Instant::now();
        while let Some((name, round)) = self.next() {
            // In the Trash a row is known by its whole path.
            let path = if name.starts_with('/') {
                name.to_string()
            } else {
                file_work::join(&self.path, &name)
            };
            if apart.contains(&path) {
                continue;
            }
            let wanted =
                |_: &Inside| self.errand.check().is_ok() && locked(&self.queue).round == round;
            let Some(inside) = count(&path, &apart, wanted) else { continue };
            found.push((name, inside));
            if told.elapsed() >= TELL_EVERY {
                let _ = self.errand.tell_aside(Told::Inside(std::mem::take(&mut found)));
                told = Instant::now();
            }
        }
        if !found.is_empty() {
            let _ = self.errand.tell_aside(Told::Inside(found));
        }
    }

    /// The next folder with the round it is of. With none left the thread
    /// ends: that is noted in one step with it, so that a folder that comes
    /// a moment later gets a thread.
    fn next(&self) -> Option<(Name, u64)> {
        let mut queue = locked(&self.queue);
        let near = queue.seen.iter().find(|name| queue.names.contains(*name));
        let name = near.or_else(|| queue.names.iter().next()).cloned();
        match name.filter(|_| self.errand.check().is_ok()) {
            Some(name) => {
                queue.names.remove(&name);
                Some((name, queue.round))
            }
            None => {
                queue.runs = false;
                None
            }
        }
    }
}

/// What the files and folders `paths` hold together, counted by a thread of
/// low priority: how far it is four times a second, and at the end what is
/// [`whole`](Inside::whole). The count ends when nobody listens. For the
/// properties of what was chosen.
pub fn inside(paths: Vec<String>) -> impl Stream<Item = Inside> + Send + use<> {
    let (sender, counts) = unbounded_channel();
    let work = move || {
        let _ = set_priority(Who::Process(0), NICE);
        let mounts = Mounts::now();
        let mut sum = Inside::default();
        let mut told = Instant::now();
        for path in paths {
            let go_on = |inside: &Inside| {
                if told.elapsed() < SAY_EVERY {
                    return !sender.is_closed();
                }
                told = Instant::now();
                sender.send(sum.and(inside)).is_ok()
            };
            let Some(inside) = count(&path, &mounts.apart_in(&path), go_on) else { return };
            sum = sum.and(&inside);
        }
        let _ = sender.send(Inside { whole: true, ..sum });
    };
    // Without a thread nothing is told, and the window keeps its dash.
    let _ = std::thread::Builder::new().name("sizes".to_owned()).spawn(work);
    Counts(counts)
}

struct Counts(UnboundedReceiver<Inside>);

impl Stream for Counts {
    type Item = Inside;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Inside>> {
        self.0.poll_recv(context)
    }
}

impl Inside {
    /// Both together, as a count that goes on.
    fn and(&self, other: &Inside) -> Inside {
        Inside {
            bytes: self.bytes + other.bytes,
            files: self.files + other.files,
            folders: self.folders + other.folders,
            closed: self.closed + other.closed,
            whole: false,
        }
    }
}

/// A folder on the way down.
struct Level {
    dir: Dir,
    path: String,
    /// The folders in it that are still to be counted.
    folders: Vec<OsString>,
}

/// A count that runs.
struct Count<G> {
    inside: Inside,
    /// The files with several names that were counted.
    links: HashSet<(u64, u64)>,
    met: u64,
    go_on: G,
}

/// Counts what `path` holds but for the folders `apart`, or the one file it
/// is; none if `go_on`, which is asked now and then, says that nobody wants
/// to know.
fn count(
    path: &str,
    apart: &HashSet<String>,
    go_on: impl FnMut(&Inside) -> bool,
) -> Option<Inside> {
    let mut count = Count { inside: Inside::default(), links: HashSet::new(), met: 0, go_on };
    let mut way = Vec::new();
    match Dir::open(path) {
        Ok(dir) => way.push(count.level(dir, path.to_owned())?),
        Err(error) if error.raw_os_error() == Some(libc::ENOTDIR) => {
            let status = std::fs::symlink_metadata(path).ok();
            let bytes = status.filter(Metadata::is_file).map_or(0, |status| status.len());
            return Some(Inside { bytes, files: 1, whole: true, ..Inside::default() });
        }
        Err(_) => count.inside.closed += 1,
    }
    while let Some(level) = way.last_mut() {
        let Some(name) = level.folders.pop() else {
            way.pop();
            continue;
        };
        let path = file_work::join(&level.path, &name.to_string_lossy());
        if apart.contains(&path) {
            continue;
        }
        count.inside.folders += 1;
        match level.dir.dir_at(&name) {
            Ok(dir) if way.len() < DEEPEST => way.push(count.level(dir, path)?),
            _ => count.inside.closed += 1,
        }
    }
    Some(Inside { whole: true, ..count.inside })
}

impl<G: FnMut(&Inside) -> bool> Count<G> {
    /// Counts the files in `dir`, and notes the folders.
    fn level(&mut self, dir: Dir, path: String) -> Option<Level> {
        let mut folders = Vec::new();
        let Ok(mut names) = dir.names_iter() else {
            self.inside.closed += 1;
            return Some(Level { dir, path, folders });
        };
        loop {
            self.met += 1;
            if self.met.is_multiple_of(LOOK_EVERY) && !(self.go_on)(&self.inside) {
                return None;
            }
            match names.read_typed() {
                Ok(Some((name, Some(libc::S_IFDIR)))) => folders.push(name),
                Ok(Some((name, kind))) => {
                    if self.file(&dir, &name, kind) == What::Folder {
                        folders.push(name);
                    }
                }
                Ok(None) => break,
                Err(_) => {
                    self.inside.closed += 1;
                    break;
                }
            }
        }
        Some(Level { dir, path, folders })
    }

    /// Counts the file `name` in `dir`, and says what it is, which the
    /// drive's list may not have told in `kind`.
    fn file(&mut self, dir: &Dir, name: &OsStr, kind: Option<mode_t>) -> What {
        let known = kind.map(what);
        if let Some(known @ (What::Link | What::Special)) = known {
            self.inside.files += 1;
            return known;
        }
        // One that was deleted meanwhile is none.
        let Ok(Some(status)) = dir.stat_at(name) else { return What::Special };
        let what = what(status.st_mode);
        if what == What::Folder
            || status.st_nlink > 1 && !self.links.insert((status.st_dev, status.st_ino))
        {
            return what;
        }
        self.inside.files += 1;
        if what == What::File {
            self.inside.bytes += u64::try_from(status.st_size).unwrap_or(0);
        }
        what
    }
}
