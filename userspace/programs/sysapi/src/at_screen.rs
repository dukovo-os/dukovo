// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who is at the screen, as sessiond(8) keeps it in
//! `/system/live/sessiond/front`: the number of the account whose session
//! is in front and not locked, or nothing while nobody's is (ADR 1223).
//!
//! sessiond writes the file beside itself and renames it into its place,
//! so a reader finds it whole, and a service that must act when another
//! person comes watches the folder. Neither waits for the other: on a
//! machine without a sign-in screen, and while sessiond is not running,
//! the file is not there or stays as it is, and nothing here waits for
//! it.

use std::ops::RangeInclusive;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;

use crate::dir::Dir;
use crate::strip_os_error;
use crate::watch::Watch;

/// sessiond's live folder.
const FOLDER: &str = "/system/live/sessiond";

/// The file in it.
const FILE: &str = "front";

/// The numbers of people's accounts, which the crate `accounts` gives out.
const PEOPLE: RangeInclusive<u32> = 1000..=59999;
/// More than an account's number and the end of its line take.
const MOST: u64 = 16;

/// sessiond's word on who is at the screen, and a watch of it.
pub struct AtScreen {
    /// The folder and its watch. None if it cannot be opened or watched, and
    /// once the watch failed: nobody is taken to be there then, as a person
    /// who was may have gone.
    folder: Option<(Dir, Watch)>,
}

impl AtScreen {
    /// Opens sessiond's folder and watches it. If it cannot, `say` is given
    /// a line for the log that says so, and nobody is ever there.
    pub fn open(say: impl FnOnce(&str)) -> AtScreen {
        AtScreen::of(FOLDER, say)
    }

    /// [`open`](AtScreen::open), of the folder at `path`.
    fn of(path: &str, say: impl FnOnce(&str)) -> AtScreen {
        // Watched before it is first read, so that no change is missed.
        let watched = Watch::new().and_then(|watch| {
            watch.folder(Path::new(path))?;
            Ok(watch)
        });
        let folder = watched
            .and_then(|watch| Ok((Dir::open(path)?, watch)))
            .map_err(|error| {
                say(&format!(
                    "cannot watch {path}: {}; nobody is taken to be at the screen",
                    strip_os_error(&error)
                ));
            })
            .ok();
        AtScreen { folder }
    }

    /// What can be read once another person may be at the screen.
    pub fn changes(&self) -> Option<BorrowedFd<'_>> {
        self.folder.as_ref().map(|(_, watch)| watch.as_fd())
    }

    /// The account of the person at the screen, if somebody is. The
    /// changes until here are taken: [`changes`](AtScreen::changes) tells
    /// of later ones.
    pub fn read(&mut self) -> Option<u32> {
        // A watch that cannot be read would be ready for good, and the
        // service never at rest.
        self.folder.take_if(|(_, watch)| watch.changes().is_err());
        front(&self.folder.as_ref()?.0)
    }
}

/// The account of the person at the screen, if somebody is, for a command
/// that asks once.
pub fn person() -> Option<u32> {
    front(&Dir::open(FOLDER).ok()?)
}

/// What the file in `folder` says. One that is not there, or does not hold
/// a person's number, says that nobody is there.
fn front(folder: &Dir) -> Option<u32> {
    let (text, _) = folder.read(FILE, MOST).ok()?;
    let number = std::str::from_utf8(&text).ok()?.trim_end().parse().ok()?;
    PEOPLE.contains(&number).then_some(number)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::Duration;

    use super::*;
    use crate::poll::{self, PollFd};

    /// An empty folder in place of sessiond's, for the test `name`.
    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("at-screen-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    /// Has the file of `folder` say `text`, as sessiond does.
    fn say(folder: &Path, text: &str) {
        fs::write(folder.join("front.new"), text).unwrap();
        fs::rename(folder.join("front.new"), folder.join(FILE)).unwrap();
    }

    fn changed(at_screen: &AtScreen) -> bool {
        let mut fds = [PollFd::new(at_screen.changes().unwrap(), libc::POLLIN)];
        poll::poll(&mut fds, Some(Duration::ZERO)).unwrap() > 0
    }

    #[test]
    fn it_tells_when_another_person_comes_and_who() {
        let path = folder("changes");
        let mut at_screen = AtScreen::of(path.to_str().unwrap(), |line| panic!("{line}"));
        assert_eq!(at_screen.read(), None, "no sessiond yet");
        assert!(!changed(&at_screen));
        for (text, person) in [("1000\n", Some(1000)), ("", None), ("1001\n", Some(1001))] {
            say(&path, text);
            assert!(changed(&at_screen));
            assert_eq!(at_screen.read(), person);
            assert!(!changed(&at_screen), "it is at rest until the next change");
        }
        let _ = fs::remove_dir_all(&path);
    }

    #[test]
    fn what_is_no_persons_number_is_nobody() {
        let path = folder("numbers");
        let folder = Dir::open(path.to_str().unwrap()).unwrap();
        assert_eq!(front(&folder), None);
        for text in ["0\n", "999\n", "60000\n", "-1000", "alice\n", "1000 1001\n", "\n"] {
            say(&path, text);
            assert_eq!(front(&folder), None, "{text:?}");
        }
        say(&path, &"1".repeat(40));
        assert_eq!(front(&folder), None, "more than a number takes");
        say(&path, "59999\n");
        assert_eq!(front(&folder), Some(59999));
        let _ = fs::remove_dir_all(&path);
    }

    #[test]
    fn without_sessionds_folder_nobody_is_there_and_nothing_waits() {
        let mut said = String::new();
        let mut at_screen = AtScreen::of("/nowhere/at/all", |line| said = line.to_string());
        assert!(said.starts_with("cannot watch /nowhere/at/all: "), "{said}");
        assert!(at_screen.changes().is_none());
        assert_eq!(at_screen.read(), None);
    }
}
