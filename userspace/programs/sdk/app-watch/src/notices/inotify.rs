// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notices by inotify, which follows each folder by itself.

use std::collections::{BTreeSet, HashSet};
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;

use libc::POLLIN;
use sysapi::fd::pipe;
use sysapi::poll::{PollFd, poll};
use sysapi::watch::{Changed, Watch, Watched};

/// The notices of some folders, until it is dropped.
#[derive(Debug)]
pub(crate) struct Notices {
    watch: Arc<Watch>,
    followed: HashSet<Watched>,
    /// The end of a pipe that the thread waits on beside the notices, and
    /// the thread. The pipe is closed first, which ends the thread.
    listening: Option<(OwnedFd, JoinHandle<()>)>,
}

impl Notices {
    /// Notices of no folder yet, each of which calls `notice` on a thread of
    /// their own. The folders that are passed over are never followed, so
    /// there is nothing to do for them.
    pub(crate) fn new(_: &[PathBuf], notice: impl Fn() + Send + 'static) -> io::Result<Notices> {
        let watch = Arc::new(Watch::new()?);
        let (end, ends) = pipe()?;
        let heard = Arc::clone(&watch);
        let thread = std::thread::Builder::new()
            .name("notices".into())
            .spawn(move || listen(&heard, &end, &notice))?;
        Ok(Notices { watch, followed: HashSet::new(), listening: Some((ends, thread)) })
    }

    /// Follows `folders` and no others, and says whether there is one among
    /// them that was not followed until now, whose changes before this
    /// call gave no notice.
    ///
    /// # Errors
    ///
    /// When the person has too many watches.
    pub(crate) fn follow(&mut self, folders: &BTreeSet<PathBuf>) -> io::Result<bool> {
        // Each is asked for anew, since a folder at the same path may be
        // another one by now. One that is followed already stays as it is.
        let mut followed = HashSet::new();
        for folder in folders {
            match self.watch.folder_and_files(folder) {
                Ok(watched) => {
                    followed.insert(watched);
                }
                // Gone, or not to be read: the look finds nothing there
                // either.
                Err(why)
                    if matches!(
                        why.kind(),
                        io::ErrorKind::NotFound
                            | io::ErrorKind::NotADirectory
                            | io::ErrorKind::PermissionDenied
                    ) => {}
                Err(why) => return Err(why),
            }
        }
        for gone in self.followed.difference(&followed) {
            self.watch.stop(*gone);
        }
        let more = followed.difference(&self.followed).next().is_some();
        self.followed = followed;
        Ok(more)
    }
}

impl Drop for Notices {
    fn drop(&mut self) {
        if let Some((end, thread)) = self.listening.take() {
            drop(end);
            // It cannot be mended here if it panicked, and gives nothing.
            let _ = thread.join();
        }
    }
}

/// Calls `notice` for what `watch` hears, until the other end of `end`
/// closes.
fn listen(watch: &Watch, end: &OwnedFd, notice: &dyn Fn()) {
    loop {
        let mut fds = [PollFd::new(watch.as_fd(), POLLIN), PollFd::new(end.as_fd(), POLLIN)];
        match poll(&mut fds, None) {
            Err(why) if why.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
            Ok(_) if fds[1].revents() != 0 => return,
            Ok(_) => {}
        }
        // Notices that cannot be read may have been of anything.
        let news = watch.changes().map_or(true, |changes| {
            changes.iter().any(|change| !matches!(change, Changed::Ended(_)))
        });
        if news {
            notice();
        }
    }
}
