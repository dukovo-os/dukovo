// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notices of a file, of its folder and of the way to it, which wake a
//! [`Look`](super::Look): those that Dukovo and Linux give, and docd's for a
//! file that it serves.
//!
//! That a folder farther above was moved or taken away, only that folder
//! tells, so each of them is listened to as well. A drive that is attached
//! makes a folder for itself, which is told, and then covers it, which is
//! not: while a file is missing, a folder that is made on the way to it has
//! the file looked for a few more times ([`BySystem::later`]).

mod by_docd;

use std::ffi::OsString;
use std::fs;
use std::mem;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sysapi::watch::{AsyncWatch, Changed, Watch, Watched};
use tokio::time::{Instant, sleep, timeout};

use self::by_docd::ByDocd;
use super::LOOK_EVERY;
use crate::file::{FileRef, Identity};
use crate::log;

/// How long the notices must be quiet before a look, and how long a file
/// that never is quiet, such as a log, waits at most.
pub(super) const QUIET: Duration = Duration::from_millis(50);
const WAIT_MOST: Duration = Duration::from_millis(500);

/// How soon after a folder was made on the way to a missing file it is
/// looked for though nothing is told, and after how long a wait that
/// doubles each time no more: a large drive takes seconds to attach.
const SOON: Duration = Duration::from_millis(250);
const LATE: Duration = Duration::from_secs(16);

/// `folder`, or the current one for the empty path above a bare name.
fn or_here(folder: &Path) -> &Path {
    if folder.as_os_str().is_empty() { Path::new(".") } else { folder }
}

fn exists(folder: &Path) -> bool {
    or_here(folder).is_dir()
}

/// The notices of one file.
pub(super) enum Notices {
    /// The system's.
    BySystem(BySystem),
    /// docd's.
    ByDocd(ByDocd),
}

impl Notices {
    /// Those of `file`, or none where the system has no notices to give.
    pub(super) fn of(file: &FileRef) -> Option<Notices> {
        match ByDocd::of(file) {
            Some(by) => Some(Notices::ByDocd(by)),
            None => BySystem::new().map(Notices::BySystem),
        }
    }

    /// Listens for the file at `path`, whose identity is `identity` if it
    /// is there. Returns whether a look before this has seen all there was
    /// to see, or what it did not see wakes the next one.
    pub(super) fn listen(&mut self, path: PathBuf, identity: Option<Identity>) -> bool {
        match self {
            Notices::BySystem(by) => by.listen(path, identity),
            Notices::ByDocd(by) => {
                by.listen(path);
                true
            }
        }
    }

    /// Whether the file was written, or a name in the folder changed, since
    /// the last call, though it may look the same.
    pub(super) fn take_written(&mut self) -> bool {
        match self {
            Notices::BySystem(by) => mem::take(&mut by.written),
            Notices::ByDocd(_) => false,
        }
    }

    /// Waits until there may be something new.
    pub(super) async fn wait(&mut self) {
        match self {
            Notices::BySystem(by) => by.wait().await,
            Notices::ByDocd(by) => by.wait().await,
        }
    }
}

/// Whether a drive, or another tree of files, is attached at `folder`, which
/// is in `above`.
fn is_attached(folder: &Path, above: &Path) -> bool {
    let device = |path: &Path| fs::metadata(or_here(path)).map(|found| found.dev()).ok();
    device(folder) != device(above)
}

/// The system's notices of one file.
pub(super) struct BySystem {
    fd: AsyncWatch,
    on: Option<On>,
    /// The file was written, or a name in the folder changed, since the
    /// last look, which its size and time need not show for two in one
    /// tick of the clock.
    written: bool,
    /// The nearest folder above the file that there was at the last look.
    nearest: Option<PathBuf>,
    /// When to look for a missing file though nothing is told.
    later: Option<Duration>,
}

/// What the notices are of.
#[derive(Debug)]
struct On {
    path: PathBuf,
    identity: Option<Identity>,
    /// The file itself, or the folder.
    file: Option<Watched>,
    /// The folders above it that there are, each with the name in it to
    /// hear of.
    above: Vec<(Watched, OsString)>,
}

impl BySystem {
    /// None where the system has no notices to give.
    pub(super) fn new() -> Option<BySystem> {
        let fd = Watch::new().and_then(AsyncWatch::new);
        let fd = fd.inspect_err(|error| {
            log::info(format_args!("files are looked at every {LOOK_EVERY:?}: {error}"));
        });
        Some(BySystem { fd: fd.ok()?, on: None, written: false, nearest: None, later: None })
    }

    /// Listens for the file at `path`, whose identity is `identity` if it
    /// is there. Returns whether it already did.
    pub(super) fn listen(&mut self, path: PathBuf, identity: Option<Identity>) -> bool {
        // A folder made on the way to a file that is missing is nearer to
        // it than the one that was listened to.
        let nearest = path.ancestors().skip(1).find(|folder| exists(folder));
        let is_nearer = nearest > self.nearest.as_deref();
        let has_moved = nearest != self.nearest.as_deref();
        self.later = match self.later {
            _ if identity.is_some() => None,
            _ if is_nearer && self.nearest.is_some() => Some(SOON),
            later => later,
        };
        if has_moved {
            self.nearest = nearest.map(PathBuf::from);
        } else if let Some(on) = &self.on
            && on.path == path
            && on.identity == identity
        {
            return true;
        }
        let watch = self.fd.watch();
        if let Some(on) = self.on.take() {
            on.file.into_iter().for_each(|watched| watch.stop(watched));
            on.above.into_iter().for_each(|(watched, _)| watch.stop(watched));
        }
        // The nearest last, since one folder has one watch, whichever links
        // lead to it: the last way of listening to it is the one that counts.
        let way: Vec<_> = path.ancestors().zip(path.ancestors().skip(1)).collect();
        let above = way.into_iter().rev().filter_map(|(inner, folder)| {
            let name = inner.file_name()?.to_owned();
            let hears_names = Some(folder) == nearest || is_attached(inner, folder);
            let folder = or_here(folder);
            let watched = if hears_names { watch.folder(folder) } else { watch.place(folder) };
            Some((watched.ok()?, name))
        });
        let above: Vec<_> = above.collect();
        let file = watch.folder(&path).or_else(|_| watch.file(&path));
        if let (Err(error), true) = (&file, above.is_empty()) {
            log::info(format_args!("a watched file is looked at every {LOOK_EVERY:?}: {error}"));
        }
        self.on = Some(On { path, identity, file: file.ok(), above });
        false
    }

    /// Waits until there may be something new.
    pub(super) async fn wait(&mut self) {
        if self.on.as_ref().is_some_and(|on| on.file.is_none() && on.above.is_empty()) {
            return sleep(LOOK_EVERY).await;
        }
        if let Some(later) = self.later {
            let heard = timeout(later, async { while !self.heard().await {} }).await;
            if heard.is_err() {
                self.later = Some(later * 2).filter(|later| *later <= LATE);
                return;
            }
        } else {
            while !self.heard().await {}
        }
        // More may follow at once: half a save, or the next of many.
        let since = Instant::now();
        while since.elapsed() < WAIT_MOST && timeout(QUIET, self.heard()).await.is_ok() {}
    }

    /// Waits for notices, and says whether one is of the file.
    async fn heard(&mut self) -> bool {
        let changes = match self.fd.changes().await {
            Ok(changes) => changes,
            Err(error) => {
                log::info(format_args!("a watched file's notices failed: {error}"));
                sleep(LOOK_EVERY).await;
                return true;
            }
        };
        let Some(on) = &self.on else { return true };
        let mut news = false;
        let mut ended = false;
        for change in changes {
            match change {
                Changed::Any => news = true,
                Changed::Written(watched) => {
                    self.written |= Some(watched) == on.file;
                    news |= self.written;
                }
                Changed::Of(watched, name) => {
                    // A name in the folder changed, which its own size and
                    // time need not show either.
                    self.written |= Some(watched) == on.file && name.is_some();
                    news |= Some(watched) == on.file
                        || on.above.iter().any(|(above, of)| {
                            *above == watched && name.as_ref().is_none_or(|name| name == of)
                        });
                }
                Changed::Ended(watched) => {
                    let is_above = on.above.iter().any(|(above, _)| *above == watched);
                    ended |= is_above || Some(watched) == on.file;
                }
            }
        }
        if ended {
            self.on = None;
        }
        news || ended
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::tests::Folder;
    use super::*;

    /// Whether the wait ends within `most`.
    async fn ends(notices: &mut BySystem, most: Duration) -> bool {
        timeout(most, notices.wait()).await.is_ok()
    }

    #[test]
    fn a_folder_made_for_a_drive_has_the_file_looked_for_though_the_drive_is_not_told() {
        let folder = Folder::new();
        let drive = folder.0.join("STICK");
        let path = drive.join("plans.txt");
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let mut notices = BySystem::new().unwrap();
            assert!(!notices.listen(path.clone(), None));
            assert!(!ends(&mut notices, SOON * 2).await, "nothing is on its way");
            fs::create_dir(&drive).unwrap();
            assert!(ends(&mut notices, WAIT_MOST * 10).await, "the folder is told");
            assert!(!notices.listen(path.clone(), None));
            for _ in 0..2 {
                assert!(ends(&mut notices, LATE).await, "it looks again by itself");
                assert!(notices.listen(path.clone(), None));
            }
            // The file is there: only what is told counts.
            let identity = Identity::of(&fs::metadata(&folder.0).unwrap());
            notices.listen(path.clone(), Some(identity));
            assert!(!ends(&mut notices, SOON * 6).await);
        });
    }
}
