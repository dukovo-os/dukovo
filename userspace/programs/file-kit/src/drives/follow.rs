// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thread that follows the drives: it waits for volumed's list to change
//! and asks the open drives for their room now and then.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use file_work::drives::List;
use tokio::sync::mpsc::UnboundedSender;

use super::{Drive, News, Room, main_disk_alone, seen};
use crate::bell::Bell;
use crate::following::{Following, Watching, Woken};

/// How often the drives are asked for their room. Nothing tells when it
/// changes; the kernel answers from its memory, so a disk that sleeps goes
/// on sleeping.
const ROOM_EVERY: Duration = Duration::from_secs(10);

/// The drives in `list` as the account `me` sees them, but not their room.
pub(super) fn read(list: &Path, me: u32) -> Vec<Drive> {
    look(list, me, |_| None)
}

fn look(list: &Path, me: u32, room: impl Fn(&str) -> Option<Room>) -> Vec<Drive> {
    // volumed has not written it yet, or never does: on a build machine.
    let list = std::fs::read_to_string(list).ok().and_then(|text| List::read(&text).ok());
    let called = |uid: u32| {
        let user = sysapi::users::user_by_id(uid).ok().flatten();
        user.map_or_else(|| uid.to_string(), |user| user.name).into()
    };
    seen(list.unwrap_or_else(main_disk_alone), me, room, called)
}

fn room(path: &str) -> Option<Room> {
    Room::at(Path::new(path))
}

/// Follows the list `list` for the account `me`.
pub(super) fn start(list: PathBuf, me: u32) -> Following<News> {
    Following::start("drives", move |bell, to| follow(&list, me, bell, to))
}

/// Tells the drives at first, and again when a person would see a
/// difference, until nobody listens.
fn follow(list: &Path, me: u32, bell: &Bell, to: &UnboundedSender<News>) {
    let mut watching = Watching::new([list]);
    let mut told: Option<Arc<[Drive]>> = None;
    loop {
        let drives: Arc<[Drive]> = look(list, me, room).into();
        if told.as_ref().is_none_or(|told| is_other(told, &drives)) {
            if to.send(News(Arc::clone(&drives))).is_err() {
                return;
            }
            told = Some(drives);
        }
        if watching.wait(bell, to, Some(Instant::now() + ROOM_EVERY)) == Woken::Alone {
            return;
        }
    }
}

/// Whether a person would see `now` differ from `told`. The last bytes of
/// the room change all the time on the disk that the system writes to.
fn is_other(told: &[Drive], now: &[Drive]) -> bool {
    told.len() != now.len()
        || told.iter().zip(now).any(|(told, now)| {
            told.said != now.said
                || told.other != now.other
                || match (told.room, now.room) {
                    (Some(told), Some(now)) => is_other_room(told, now),
                    (told, now) => told != now,
                }
        })
}

/// Room is said with three digits at the most.
fn is_other_room(told: Room, now: Room) -> bool {
    told.total != now.total
        || told.is_nearly_full() != now.is_nearly_full()
        || told.free.abs_diff(now.free) > told.free / 1_000
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::{Scratch, next};

    #[test]
    fn drives_that_come_and_go_are_told() {
        let scratch = Scratch::new();
        let list = scratch.path("drives.json");
        let write = |names: &[&str]| {
            let mut all = main_disk_alone();
            for name in names {
                let mut drive = all.drives[0].clone();
                (drive.name, drive.kind) = (Some((*name).into()), file_work::drives::Kind::Usb);
                all.drives.push(drive);
            }
            scratch.write("new", &all.write());
            scratch.rename("new", "drives.json");
        };
        let mut followed = start(list.into(), 1000);
        let mut names = || {
            let News(all) = next(&mut followed);
            assert!(all[0].room.is_some_and(|room| room.total > 0));
            all.iter().filter_map(|drive| drive.said.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(names(), [""; 0], "the main disk is there without a list");
        write(&["A"]);
        assert_eq!(names(), ["A"]);
        write(&["A", "B"]);
        assert_eq!(names(), ["A", "B"]);
        write(&[]);
        assert_eq!(names(), [""; 0]);
    }

    #[test]
    fn a_little_more_or_less_room_is_no_news() {
        let room = |free| Room { free, total: 500_000_000_000 };
        assert!(!is_other_room(room(100_000_000_000), room(100_000_004_096)));
        assert!(is_other_room(room(100_000_000_000), room(99_000_000_000)));
        assert!(is_other_room(room(5_000_000_000), room(4_999_999_999)), "it is nearly full now");
    }
}
