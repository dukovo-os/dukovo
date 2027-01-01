// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Following what becomes of a file while an app shows it: `watch`
//! (section 18.2 of the design).
//!
//! The system's notices say only when to look: they come several for one
//! save, and an editor that saves by renaming a new file over the old
//! tells of a file removed. So a [`Look`] compares the file, found as
//! every call of its [`FileRef`] finds it, with what it was, and that is
//! what the app hears. Notices of the file and of its folder wake it, once
//! they have been quiet for a moment, so that a file is not read while it
//! is half written; on macOS and Windows, where an app is only shown to its
//! developer, it looks now and then instead. What other programs do to a
//! file that docd(8) serves gives an app no notice, so docd says when to look
//! at that one. A change nobody hears of: [`Look::look`] compares,
//! [`Notices`] wakes.

use std::ffi::OsString;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use futures_core::Stream;
use tokio::time::sleep;

use super::follow::Located;
use super::{FileErrorKind, FileRef, Seen, on_pool};
use crate::log;
use crate::subscription::stream::{Flow, Flowed};
use notices::{BySystem, Notices};

#[cfg_attr(not(any(target_os = "linux", target_os = "radix")), path = "watch/elsewhere.rs")]
mod notices;

/// Says what became of a watched file, or folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileChange {
    /// It holds something else: a file was written, also by the app
    /// itself, or replaced by a new one; a file or folder was added to a
    /// folder, taken from it or renamed in it. A file that was removed and
    /// is there again has changed too.
    Changed,
    /// It has another name in the same folder. This is the file, with its
    /// new name.
    Renamed(FileRef),
    /// It was removed, or moved to another folder.
    Removed,
}

/// How often to look where the system gives no notices.
const LOOK_EVERY: Duration = Duration::from_secs(5);

/// How many times one look starts again because the file moved under it.
const TRIES: usize = 4;

/// What a file is, at one look.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    There { name: Option<OsString>, seen: Seen },
    Gone,
}

/// A watched file, and what the last look found of it.
pub(crate) struct Look {
    file: FileRef,
    last: Option<Found>,
}

impl Look {
    /// The file as the app last saw it: what changed since comes first.
    pub(crate) fn at(file: FileRef) -> Look {
        let seen = file.state().seen;
        let name = name_of(&file.path());
        let last = seen.map(|seen| Found::There { name, seen });
        Look { file, last }
    }

    /// What became of the file since the last look, one change at a time.
    /// It reads the disk.
    pub(crate) fn look(&mut self) -> Option<FileChange> {
        let found = match self.file.locate() {
            Ok(Located::Path(path, metadata)) => {
                Found::There { name: name_of(&path), seen: Seen::of(&metadata) }
            }
            // Its handle still reads it, but it has left its folder.
            Ok(Located::Held(_)) => Found::Gone,
            Err(error) if error.kind() == FileErrorKind::NotFound => Found::Gone,
            Err(error) => {
                log::debug(format_args!("{:?} is watched, but not seen: {error}", self.file));
                return None;
            }
        };
        let last = self.last.replace(found.clone())?;
        match (last, found) {
            (Found::There { name: old, seen: before }, Found::There { name, .. })
                if old != name =>
            {
                // Whether it changed as well, the next look finds.
                self.last = Some(Found::There { name, seen: before });
                Some(FileChange::Renamed(self.file.clone()))
            }
            (Found::There { .. }, Found::Gone) => Some(FileChange::Removed),
            (last, found) => (last != found).then_some(FileChange::Changed),
        }
    }
}

fn name_of(path: &Path) -> Option<OsString> {
    path.file_name().map(OsString::from)
}

/// One watched file, off the UI thread.
struct Watching {
    look: Look,
    notices: Option<Notices>,
}

impl Watching {
    /// The next change. A look and the notices are on the blocking pool,
    /// since a disk may be slow.
    async fn next(mut self) -> (Watching, FileChange) {
        loop {
            let (watching, change) = on_pool(move || {
                let change = self.look();
                (self, change)
            })
            .await;
            self = watching;
            if let Some(change) = change {
                return (self, change);
            }
            match &mut self.notices {
                Some(notices) => notices.wait().await,
                None => sleep(LOOK_EVERY).await,
            }
        }
    }

    /// Looks, and has the notices be of what the look found, so that no
    /// change comes between the two.
    fn look(&mut self) -> Option<FileChange> {
        let written = self.notices.as_mut().is_some_and(Notices::take_written);
        for _ in 0..TRIES {
            let change = self.look.look();
            if change.is_some() {
                return change;
            }
            if written && matches!(self.look.last, Some(Found::There { .. })) {
                return Some(FileChange::Changed);
            }
            let identity = match &self.look.last {
                Some(Found::There { seen, .. }) => Some(seen.identity),
                _ => None,
            };
            let path = self.look.file.path();
            if self.notices.as_mut().is_none_or(|notices| notices.listen(path, identity)) {
                break;
            }
        }
        None
    }
}

/// The changes of the file of `look`, for as long as they are taken.
pub(crate) fn changes(look: Look) -> Flow {
    let first = async move {
        let notices = Notices::of(&look.file);
        Watching { look, notices }.next().await
    };
    Box::pin(Changes { next: Box::pin(first) })
}

/// Calls `hears` each time the file at `path` may have changed, until it says
/// that nobody hears any more. What it was is for the caller to compare. It
/// ends at once where the system gives no notices.
pub(crate) async fn each_notice(path: PathBuf, hears: impl Fn() -> bool) {
    let Some(mut notices) = BySystem::new() else { return };
    loop {
        let looked = path.clone();
        let (ready, back) = on_pool(move || {
            let mut ready = false;
            // Listened to again until nothing moved between the two.
            for _ in 0..TRIES {
                let metadata = fs::metadata(&looked).ok();
                let identity = metadata.map(|metadata| Seen::of(&metadata).identity);
                ready = notices.listen(looked.clone(), identity);
                if ready {
                    break;
                }
            }
            (ready, notices)
        })
        .await;
        notices = back;
        if !hears() {
            return;
        }
        if ready {
            notices.wait().await;
        } else {
            sleep(LOOK_EVERY).await;
        }
    }
}

struct Changes {
    next: Pin<Box<dyn Future<Output = (Watching, FileChange)> + Send>>,
}

impl Stream for Changes {
    type Item = Flowed;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Flowed>> {
        let (watching, change) = ready!(self.next.as_mut().poll(context));
        self.next = Box::pin(watching.next());
        Poll::Ready(Some(Flowed::Item(Box::new(change))))
    }
}

crate::recording::kept::own_variants!(FileChange { Changed, Removed; Renamed(file) });

#[cfg(test)]
mod tests {
    use std::fs;
    use std::future::poll_fn;
    use std::path::PathBuf;

    use tokio::time::timeout;

    use super::super::service::stand_in::StandIn;
    use super::super::tests::Folder;
    use super::notices::QUIET;
    use super::*;

    const LONG: Duration = Duration::from_secs(10);

    /// Runs `test` as an app's task runs, with the changes of `file`.
    fn watching<F: Future<Output = ()>>(file: &FileRef, test: impl FnOnce(Flow) -> F) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let mut flow = changes(Look::at(file.clone()));
            // The notices are set up once nothing is new.
            assert!(timeout(QUIET * 4, next(&mut flow)).await.is_err());
            test(flow).await;
        });
    }

    async fn next(flow: &mut Flow) -> FileChange {
        let told = poll_fn(|context| flow.as_mut().poll_next(context)).await;
        let Some(Flowed::Item(change)) = told else { panic!("a watch told {told:?}") };
        *change.downcast().unwrap()
    }

    async fn soon(flow: &mut Flow) -> FileChange {
        timeout(LONG, next(flow)).await.expect("the change is told")
    }

    async fn nothing_more(flow: &mut Flow) {
        let more = timeout(QUIET * 6, next(flow)).await;
        assert!(more.is_err(), "{more:?}");
    }

    #[test]
    fn a_save_in_parts_is_one_change() {
        let folder = Folder::new();
        let path = folder.0.join("plans.txt");
        fs::write(&path, "one").unwrap();
        watching(&FileRef::chosen(path.clone()), async |mut flow| {
            for part in 0..5 {
                fs::write(&path, format!("part {part}")).unwrap();
                sleep(QUIET / 5).await;
            }
            assert_eq!(soon(&mut flow).await, FileChange::Changed);
            nothing_more(&mut flow).await;
            // The same size again, so soon that its time may be the same.
            fs::write(&path, "part 9").unwrap();
            assert_eq!(soon(&mut flow).await, FileChange::Changed);
        });
    }

    #[test]
    fn a_new_file_renamed_over_the_old_is_a_change_and_is_followed() {
        let folder = Folder::new();
        let path = folder.0.join("plans.txt");
        fs::write(&path, "one").unwrap();
        watching(&FileRef::chosen(path.clone()), async |mut flow| {
            for text in ["two", "three"] {
                let new = folder.0.join("plans.txt.new");
                fs::write(&new, text).unwrap();
                fs::rename(&new, &path).unwrap();
                assert_eq!(soon(&mut flow).await, FileChange::Changed, "{text}");
                nothing_more(&mut flow).await;
            }
            // The new file is the one that is watched now.
            fs::write(&path, "written in place").unwrap();
            assert_eq!(soon(&mut flow).await, FileChange::Changed);
        });
    }

    #[test]
    fn a_rename_a_removal_and_a_return_are_told_as_such() {
        let folder = Folder::new();
        let path = folder.0.join("plans.txt");
        fs::write(&path, "one").unwrap();
        let file = FileRef::chosen(path.clone());
        watching(&file, async |mut flow| {
            let notes = folder.0.join("notes.txt");
            fs::rename(&path, &notes).unwrap();
            assert_eq!(soon(&mut flow).await, FileChange::Renamed(file.clone()));
            assert_eq!(file.name(), "notes.txt");
            fs::write(&notes, "longer than it was").unwrap();
            assert_eq!(soon(&mut flow).await, FileChange::Changed);
            fs::remove_file(&notes).unwrap();
            assert_eq!(soon(&mut flow).await, FileChange::Removed);
            nothing_more(&mut flow).await;
            fs::write(&notes, "again").unwrap();
            assert_eq!(soon(&mut flow).await, FileChange::Changed);
        });
    }

    #[test]
    fn a_folder_changes_with_the_names_in_it_and_not_with_what_its_files_hold() {
        let folder = Folder::new();
        let path = folder.0.join("Trip");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("a"), "one").unwrap();
        watching(&FileRef::chosen(path.clone()), async |mut flow| {
            fs::write(path.join("a"), "two").unwrap();
            nothing_more(&mut flow).await;
            fs::write(path.join("b"), "new").unwrap();
            assert_eq!(soon(&mut flow).await, FileChange::Changed);
            fs::remove_file(path.join("a")).unwrap();
            assert_eq!(soon(&mut flow).await, FileChange::Changed);
        });
    }

    #[test]
    fn a_file_whose_folder_goes_and_comes_back_is_heard_of_again() {
        let folder = Folder::new();
        let path = folder.0.join("Trip/plans.txt");
        fs::create_dir(folder.0.join("Trip")).unwrap();
        fs::write(&path, "one").unwrap();
        watching(&FileRef::at(path.clone()), async |mut flow| {
            fs::remove_dir_all(folder.0.join("Trip")).unwrap();
            assert_eq!(soon(&mut flow).await, FileChange::Removed);
            fs::create_dir(folder.0.join("Trip")).unwrap();
            nothing_more(&mut flow).await;
            fs::write(&path, "again").unwrap();
            assert_eq!(soon(&mut flow).await, FileChange::Changed);
        });
    }

    #[test]
    fn a_file_goes_and_comes_back_with_a_folder_far_above_it() {
        let folder = Folder::new();
        let (trip, away) = (folder.0.join("Trip"), folder.0.join("Trips"));
        let path = trip.join("2026/June/plans.txt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "one").unwrap();
        watching(&FileRef::at(path.clone()), async |mut flow| {
            for _ in 0..2 {
                fs::rename(&trip, &away).unwrap();
                assert_eq!(soon(&mut flow).await, FileChange::Removed);
                nothing_more(&mut flow).await;
                fs::rename(&away, &trip).unwrap();
                assert_eq!(soon(&mut flow).await, FileChange::Changed);
                nothing_more(&mut flow).await;
            }
            fs::write(&path, "two").unwrap();
            assert_eq!(soon(&mut flow).await, FileChange::Changed);
        });
    }

    #[test]
    fn a_file_is_heard_of_in_folders_made_one_by_one_on_the_way_to_it() {
        let folder = Folder::new();
        let path = folder.0.join("app/sync/plans.txt");
        watching(&FileRef::at(path.clone()), async |mut flow| {
            for made in ["app", "app/sync"] {
                fs::create_dir(folder.0.join(made)).unwrap();
                // The flow hears of the folder, and has nothing to tell.
                nothing_more(&mut flow).await;
            }
            fs::write(&path, "one").unwrap();
            assert_eq!(soon(&mut flow).await, FileChange::Changed);
        });
    }

    /// The file `plans.txt` of the person's, which holds "one", and the same
    /// as the app has it that they opened it with and that read it.
    fn opened(docd: &StandIn) -> (PathBuf, FileRef) {
        let theirs = docd.file("plans.txt", b"one");
        let ticket = docd.service.ticket(&[FileRef::at(&theirs)], true).unwrap();
        let file = docd.service.take(ticket, true).unwrap().remove(0);
        assert_eq!(file.read_blocking().unwrap(), b"one");
        (theirs, file)
    }

    #[test]
    fn a_file_that_docd_serves_is_looked_at_when_docd_says_so() {
        let docd = StandIn::new(true);
        let (theirs, file) = opened(&docd);
        let served = file.path();
        watching(&file, async |mut flow| {
            fs::write(&theirs, "two, longer").unwrap();
            nothing_more(&mut flow).await;
            docd.tells(&served, None);
            assert_eq!(soon(&mut flow).await, FileChange::Changed);
            // docd says it once too often.
            docd.tells(&served, None);
            nothing_more(&mut flow).await;
            docd.throws(&served);
            docd.tells(&served, None);
            assert_eq!(soon(&mut flow).await, FileChange::Removed);
        });
    }

    #[test]
    fn a_file_that_docd_followed_no_more_is_looked_at_and_followed_again() {
        let docd = StandIn::new(true);
        let (theirs, file) = opened(&docd);
        watching(&file, async |mut flow| {
            fs::write(&theirs, "two, longer").unwrap();
            docd.lets_go();
            assert_eq!(soon(&mut flow).await, FileChange::Changed);
            nothing_more(&mut flow).await;
            assert!(docd.is_followed(&file.path()));
        });
    }

    #[test]
    fn what_changed_since_the_app_last_read_the_file_comes_first() {
        let folder = Folder::new();
        let path = folder.0.join("plans.txt");
        fs::write(&path, "one").unwrap();
        let file = FileRef::at(path.clone());
        assert_eq!(file.read_blocking().unwrap(), b"one");
        fs::write(&path, "two, longer").unwrap();
        let mut look = Look::at(file.clone());
        assert_eq!(look.look(), Some(FileChange::Changed));
        assert_eq!(look.look(), None);
        // One the app never read starts from what it is.
        let mut look = Look::at(FileRef::at(path));
        assert_eq!(look.look(), None);
    }
}
