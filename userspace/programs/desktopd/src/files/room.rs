// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notice that the main disk is almost full, which comes once a day for
//! as long as it is: what is left, what the Trash would give back, and the
//! two ways to get room ([`look`]). Nothing is deleted by itself.

use std::future::poll_fn;
use std::path::Path;
use std::pin::pin;
use std::time::{Duration, SystemTime};
use std::{fs, io};

use dukui::{format, t};
use file_kit::drives::Room;
use file_kit::list::inside;
use file_work::trash;
use futures_core::Stream;
use notifications::{Does, Request, Send};

use super::work::{button, send};
use crate::store;
use crate::text::english;

/// How often the desk looks.
pub const EVERY: Duration = Duration::from_mins(5);

/// What the notice is said to be from.
pub const APP: &str = "Storage";

/// The main disk.
const DISK: &str = "/";

/// The mark, below the home folder, that is as old as the last notice.
const TOLD: &str = ".local/state/desktopd/almost-full";

/// How long after a notice the next one comes.
const AGAIN: Duration = Duration::from_hours(24);

const KEY: &str = "almost-full";

/// Looks at the main disk for the person whose home folder is `home`, and
/// gives what notifyd is asked for that, if anything. `stands` is whether a
/// notice may still show.
pub async fn look(home: &Path, stands: bool) -> Option<Request> {
    let room = Room::at(Path::new(DISK))?;
    if !room.is_nearly_full() {
        return stands.then(|| Request::Withdraw { key: KEY.to_owned() });
    }
    if was_told(home) {
        return None;
    }
    let trash = in_the_trash(home).await;
    // Without the mark it would come again each time.
    match store::replace(&home.join(TOLD), b"") {
        Ok(()) => Some(send(notice(room.free, trash))),
        Err(why) => {
            crate::log::say(&format!("cannot keep that the disk is almost full: {why}"));
            None
        }
    }
}

/// Whether a notice came less than [`AGAIN`] ago. One from the future is
/// from before the clock was set.
fn was_told(home: &Path) -> bool {
    let told = |mark: fs::Metadata| -> io::Result<bool> {
        let passed = SystemTime::now().duration_since(mark.modified()?);
        Ok(passed.is_ok_and(|passed| passed < AGAIN))
    };
    fs::metadata(home.join(TOLD)).and_then(told).unwrap_or(false)
}

/// How many bytes are in the Trash of the main disk.
async fn in_the_trash(home: &Path) -> u64 {
    let files = home.join(trash::IN_HOME).join(trash::FILES);
    let Some(files) = files.to_str() else { return 0 };
    let mut counts = pin!(inside(vec![files.to_owned()]));
    let mut bytes = 0;
    while let Some(count) = poll_fn(|cx| counts.as_mut().poll_next(cx)).await {
        bytes = count.bytes;
    }
    bytes
}

fn notice(free: u64, trash: u64) -> Send {
    let mut actions =
        vec![button("space", &t!("see-what-uses-space"), Does::OpenBySize(DISK.to_owned()))];
    let mut body = String::new();
    if trash > 0 {
        body = english(&t!("disk-almost-full-trash", size = format::bytes(trash)));
        actions.push(button("empty", &t!("empty-the-trash"), Does::EmptyTrash));
    }
    Send {
        title: english(&t!("disk-almost-full", free = format::bytes(free))),
        body,
        app: Some(APP.to_owned()),
        key: Some(KEY.to_owned()),
        open: Some("space".to_owned()),
        actions,
        ..Send::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_is_left_and_what_the_trash_would_give_back() {
        let full = notice(4_200_000_000, 1_100_000_000);
        assert_eq!(full.title, "Main disk has 4.2 GB left");
        assert_eq!(full.body, "The Trash uses 1.1 GB.");
        let words: Vec<&str> = full.actions.iter().map(|action| &*action.label).collect();
        assert_eq!(words, ["See what uses space", "Empty the Trash..."]);
        full.check().unwrap();

        let bare = notice(4_200_000_000, 0);
        assert_eq!((&*bare.body, bare.actions.len()), ("", 1));
    }

    #[test]
    fn it_comes_once_a_day() {
        let home = crate::scratch::folder("room");
        assert!(!was_told(&home));
        store::replace(&home.join(TOLD), b"").unwrap();
        assert!(was_told(&home));
        let mark = fs::File::options().write(true).open(home.join(TOLD)).unwrap();
        for (at, told) in [
            (SystemTime::now() - AGAIN, false),
            (SystemTime::now() + Duration::from_hours(2), false),
            (SystemTime::now() - AGAIN / 2, true),
        ] {
            mark.set_modified(at).unwrap();
            assert_eq!(was_told(&home), told);
        }
        fs::remove_dir_all(home).unwrap();
    }
}
