// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notices of a file and of its folder, which wake a
//! [`Look`](super::Look): those that Dukovo and Linux give, and docd's for a
//! file that it serves.

mod by_docd;

use std::ffi::OsString;
use std::mem;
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

/// The system's notices of one file.
pub(super) struct BySystem {
    fd: AsyncWatch,
    on: Option<On>,
    /// The file was written, or a name in the folder changed, since the
    /// last look, which its size and time need not show for two in one
    /// tick of the clock.
    written: bool,
}

/// What the notices are of.
#[derive(Debug)]
struct On {
    path: PathBuf,
    identity: Option<Identity>,
    /// The nearest folder above it that there was.
    nearest: Option<PathBuf>,
    /// The file itself, or the folder.
    file: Option<Watched>,
    /// The nearest folder above it that there is, and the name in it to
    /// hear of.
    above: Option<(Watched, OsString)>,
}

impl BySystem {
    /// None where the system has no notices to give.
    fn new() -> Option<BySystem> {
        let fd = Watch::new().and_then(AsyncWatch::new);
        let fd = fd.inspect_err(|error| {
            log::info(format_args!("files are looked at every {LOOK_EVERY:?}: {error}"));
        });
        Some(BySystem { fd: fd.ok()?, on: None, written: false })
    }

    /// Listens for the file at `path`, whose identity is `identity` if it
    /// is there. Returns whether it already did.
    fn listen(&mut self, path: PathBuf, identity: Option<Identity>) -> bool {
        // A folder made on the way to a file that is missing is nearer to
        // it than the one that was listened to.
        let nearest = path.ancestors().skip(1).find(|folder| exists(folder)).map(PathBuf::from);
        if let Some(on) = &self.on
            && on.path == path
            && on.identity == identity
            && on.nearest == nearest
        {
            return true;
        }
        let watch = self.fd.watch();
        if let Some(on) = self.on.take() {
            on.file.into_iter().for_each(|watched| watch.stop(watched));
            on.above.into_iter().for_each(|(watched, _)| watch.stop(watched));
        }
        let mut below = path.as_path();
        let above = path.ancestors().skip(1).find_map(|folder| {
            let name = below.file_name()?.to_owned();
            below = folder;
            Some((watch.folder(or_here(folder)).ok()?, name))
        });
        let file = watch.folder(&path).or_else(|_| watch.file(&path));
        if let (Err(error), None) = (&file, &above) {
            log::info(format_args!("a watched file is looked at every {LOOK_EVERY:?}: {error}"));
        }
        self.on = Some(On { path, identity, nearest, file: file.ok(), above });
        false
    }

    /// Waits until there may be something new.
    async fn wait(&mut self) {
        if self.on.as_ref().is_some_and(|on| on.file.is_none() && on.above.is_none()) {
            return sleep(LOOK_EVERY).await;
        }
        while !self.heard().await {}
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
                        || on.above.as_ref().is_some_and(|(above, of)| {
                            *above == watched && name.as_ref().is_none_or(|name| name == of)
                        });
                }
                Changed::Ended(watched) => {
                    let above = on.above.as_ref().is_some_and(|(above, _)| *above == watched);
                    ended |= above || Some(watched) == on.file;
                }
            }
        }
        if ended {
            self.on = None;
        }
        news || ended
    }
}
