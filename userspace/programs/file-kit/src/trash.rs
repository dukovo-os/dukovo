// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether something is in the Trash, for an icon that shows it.
//!
//! The list of what is there is docd's ([`Folder::trash`]). An icon is there
//! all day and needs none of it: it is enough to look into the folders for a
//! first name.
//!
//! [`Folder::trash`]: crate::list::Folder::trash

use std::fs;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dukui::{Commands, Subscription};
use file_work::trash::{FILES, IN_HOME, on_drive};
use sysapi::poll::{PollFd, poll};
use sysapi::watch::Watch;
use tokio::sync::mpsc::UnboundedSender;

use crate::bell::Bell;
use crate::following::Following;
use crate::places::Places;

/// How long changes are gathered before the next look, since ten thousand
/// files may be on their way out of the Trash one by one.
const GATHER: Duration = Duration::from_millis(100);

/// The folders that hold what a person threw away: one in the home and one on
/// each drive.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Trashes(Vec<PathBuf>);

impl Trashes {
    /// Those of the person `uid` in their home and on the drives that are
    /// attached at `drives`.
    pub fn of<'a>(places: &Places, uid: u32, drives: impl Iterator<Item = &'a str>) -> Trashes {
        let on_drives = drives.map(|drive| Path::new(drive).join(on_drive(uid)));
        let all = std::iter::once(Path::new(places.home()).join(IN_HOME)).chain(on_drives);
        Trashes(all.map(|trash| trash.join(FILES)).collect())
    }

    /// Whether something is in one of them. One that is not there or cannot
    /// be read counts as empty.
    #[must_use]
    pub fn hold_something(&self) -> bool {
        self.0
            .iter()
            .any(|folder| fs::read_dir(folder).is_ok_and(|mut names| names.next().is_some()))
    }

    /// Tells whether something is in them, at first and as that changes.
    pub fn news<C: Commands>(&self, make: impl Fn(bool) -> C + 'static) -> Subscription<C> {
        let trashes = self.clone();
        dukui::subscription::stream(("file-kit.trash", self.clone()), move || {
            let trashes = trashes.clone();
            Following::start("trash", move |bell, to| trashes.follow(bell, to))
        })
        .map(make)
    }

    fn follow(&self, bell: &Bell, to: &UnboundedSender<bool>) {
        let mut told = None;
        loop {
            // The watch begins before the look, so that nothing changes
            // unseen in between.
            let watch = self.watch();
            let full = self.hold_something();
            if told != Some(full) && to.send(full).is_err() {
                return;
            }
            told = Some(full);
            let mut fds = [
                PollFd::new(bell.fd(), libc::POLLIN),
                PollFd::optional(watch.as_ref().map(AsFd::as_fd), libc::POLLIN),
            ];
            // A signal is no news: another look costs little.
            let _ = poll(&mut fds, None);
            let _ = poll(&mut [PollFd::new(bell.fd(), libc::POLLIN)], Some(GATHER));
            if to.is_closed() {
                return;
            }
        }
    }

    /// Watches each folder, or the nearest above it that is there, for the
    /// first file that a person throws away makes the others.
    fn watch(&self) -> Option<Watch> {
        let watch = Watch::new().ok()?;
        for folder in &self.0 {
            let _ = folder.ancestors().find(|above| watch.folder(above).is_ok());
        }
        Some(watch)
    }
}

#[cfg(test)]
mod tests {
    use super::Trashes;
    use crate::bell::Bell;
    use crate::following::Following;
    use crate::places::Places;
    use crate::scratch::{Scratch, next};

    #[test]
    fn a_trash_that_fills_and_empties_is_told_though_it_is_not_there_at_first() {
        let scratch = Scratch::new();
        let write = |file: &str| {
            let path = scratch.path(file);
            std::fs::create_dir_all(std::path::Path::new(&path).parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        };
        let places = Places::new(scratch.path("home"));
        write("home/a.txt");
        write("stick/b.txt");
        let drive = scratch.path("stick");
        let trashes = Trashes::of(&places, 1000, [drive.as_str()].into_iter());
        let following = trashes.clone();
        let mut news = Following::start("trash", move |bell: &Bell, to| following.follow(bell, to));
        assert!(!next(&mut news));
        write("home/.local/share/Trash/files/a.txt");
        assert!(next(&mut news));
        std::fs::remove_file(scratch.path("home/.local/share/Trash/files/a.txt")).unwrap();
        assert!(!next(&mut news));
        write("stick/.Trash-1000/files/b.txt");
        assert!(next(&mut news));
        assert!(trashes.hold_something());
    }
}
