// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thread that follows the drives: it waits for volumed's list to change
//! and asks the open drives for their room when somebody calls it.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use file_work::drives::List;
use tokio::sync::mpsc::UnboundedSender;

use super::{Drive, News, Room, Source, main_disk_alone, seen};
use crate::bell::Bell;
use crate::following::{Following, Watching, Woken};

/// How often the drives are asked for their room at the most, while work
/// writes to them. The kernel answers from its memory, so a disk that sleeps
/// goes on sleeping.
const ROOM_AGAIN: Duration = Duration::from_secs(1);

/// The drives that `source` has, but not their room.
pub(super) fn read(source: &Source) -> Vec<Drive> {
    look(source, |_| None)
}

fn look(source: &Source, room: impl Fn(&str) -> Option<Room>) -> Vec<Drive> {
    // volumed has not written it yet, or never does: on a build machine.
    let list = std::fs::read_to_string(&source.list).ok().and_then(|text| List::read(&text).ok());
    let called = |uid: u32| {
        let user = sysapi::users::user_by_id(uid).ok().flatten();
        user.map_or_else(|| uid.to_string(), |user| user.name).into()
    };
    seen(list.unwrap_or_else(main_disk_alone), source.me, room, called)
}

/// Follows what `source` has.
pub(super) fn start(source: Source) -> Following<News> {
    Following::start("drives", move |bell, to| follow(&source, bell, to))
}

/// Tells the drives at first, and again when a person would see a
/// difference, until nobody listens.
fn follow(source: &Source, bell: &Bell, to: &UnboundedSender<News>) {
    let mut watching = Watching::new([source.list.as_path()]);
    let mut told: Option<Arc<[Drive]>> = None;
    loop {
        let drives: Arc<[Drive]> = look(source, |path| (source.room)(Path::new(path))).into();
        if told.as_ref().is_none_or(|told| is_other(told, &drives)) {
            if to.send(News(Arc::clone(&drives))).is_err() {
                return;
            }
            told = Some(drives);
        }
        // Without a call it sleeps until the list changes: a window at rest
        // is to wake nothing.
        let next = Instant::now() + ROOM_AGAIN;
        let mut end = None;
        loop {
            match watching.wait(bell, to, end) {
                Woken::Alone => return,
                Woken::Called => end = Some(next),
                Woken::Changed | Woken::Late => break,
            }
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
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::super::Drives;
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
        let mut followed = start(Source { list: list.into(), ..Source::of_the_system(1000) });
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
    fn the_room_is_asked_for_again_once_somebody_calls_however_often() {
        /// How many times the room was asked for.
        static ASKED: AtomicU64 = AtomicU64::new(0);
        let room = |_: &Path| {
            let asked = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
            Some(Room { free: asked, total: 1_000 })
        };
        let list = Scratch::new().path("drives.json").into();
        let drives = Drives::from_source(Source { list, me: 1000, room });
        drives.ask_room();
        let mut followed = drives.follow();
        let mut free = || {
            let News(all) = next(&mut followed);
            all[0].room.map(|room| room.free)
        };
        assert_eq!(free(), Some(1));
        for asked in [2, 3] {
            for _ in 0..5 {
                drives.ask_room();
            }
            assert_eq!(free(), Some(asked));
        }
    }

    #[test]
    fn a_little_more_or_less_room_is_no_news() {
        let room = |free| Room { free, total: 500_000_000_000 };
        assert!(!is_other_room(room(100_000_000_000), room(100_000_004_096)));
        assert!(is_other_room(room(100_000_000_000), room(99_000_000_000)));
        assert!(is_other_room(room(5_000_000_000), room(4_999_999_999)), "it is nearly full now");
    }
}
