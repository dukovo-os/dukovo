// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When files are written, on a clock the test holds.

use std::any::TypeId;
use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::file::tests::Folder;
use crate::stored::encode::Tree;
use crate::stored::held;
use crate::stored::store::{Encode, FileId, Notice, Store, Written};
use crate::task::{Event, Inbox};
use crate::{FileErrorKind, Stored};

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct Prefs {
    size: u16,
}

/// A store of one file, whose value and clock the test sets.
struct Bench {
    store: Store,
    inbox: Arc<Inbox>,
    size: Rc<Cell<u16>>,
    file: FileId,
    path: PathBuf,
}

const fn millis(time: u64) -> u64 {
    time * 1_000_000
}

impl Bench {
    /// Keeps the file in the folder `name` of `folder`.
    fn new(folder: &Folder, name: &str) -> Bench {
        let inbox = Arc::<Inbox>::default();
        let folder = folder.0.join(name);
        let mut store = Store::new(folder.clone(), Arc::clone(&inbox));
        let size = Rc::new(Cell::new(0));
        let shown = Rc::clone(&size);
        let disk = store.disk("prefs");
        let file = store.keep(
            disk,
            TypeId::of::<()>(),
            move || {
                let copy = Prefs { size: shown.get() };
                Box::new(move || Tree::of(&copy))
            },
            |disk| disk.look(|value: &Prefs| Tree::of(value).unwrap()),
        );
        Bench { store, inbox, size, file, path: folder.join("prefs.toml") }
    }

    /// Sets the value at `now`.
    fn set(&mut self, size: u16, now: u64) {
        self.size.set(size);
        self.store.changed(self.file);
        assert_eq!(self.store.wake_in(now), Some(Duration::ZERO));
        self.store.turn(now);
    }

    /// Waits for the write under way, and takes what became of it.
    fn end_write(&mut self) -> bool {
        assert!(self.inbox.wait_until(Instant::now() + Duration::from_secs(60)));
        let mut succeeded = false;
        for event in self.inbox.take() {
            let Event::Stored { file, written } = event else { panic!("only writes answer") };
            succeeded = written.is_ok();
            self.store.wrote(file, written);
        }
        succeeded
    }

    fn text(&self) -> String {
        fs::read_to_string(&self.path).unwrap_or_default()
    }

    fn is_writing(&self) -> bool {
        self.store.left() > 0
    }
}

#[test]
fn a_change_is_written_half_a_second_after_the_last() {
    let folder = Folder::new();
    let mut bench = Bench::new(&folder, "data");
    assert_eq!(bench.store.wake_in(0), None);
    bench.set(1, 0);
    bench.set(2, millis(400));
    assert_eq!(bench.store.wake_in(millis(600)), Some(Duration::from_millis(300)));
    bench.store.turn(millis(899));
    assert!(!bench.is_writing());
    bench.store.turn(millis(900));
    assert!(bench.is_writing());
    assert!(bench.end_write());
    assert_eq!(bench.text(), "size = 2\n");
    assert_eq!(bench.store.wake_in(millis(900)), None);
}

#[test]
fn changes_without_a_pause_are_written_every_five_seconds() {
    let folder = Folder::new();
    let mut bench = Bench::new(&folder, "data");
    let mut at = 0;
    while !bench.is_writing() {
        bench.set(u16::try_from(at / 100).unwrap(), millis(at));
        at += 100;
        assert!(at < 6_000, "a write is long due");
    }
    assert_eq!(at, 5_100);
    assert!(bench.end_write());
    assert_eq!(bench.text(), "size = 50\n");
}

#[test]
fn a_file_that_another_program_writes_is_told_at_once_and_one_that_was_not_there_too() {
    let folder = Folder::new();
    let mut bench = Bench::new(&folder, "data");
    fs::create_dir_all(bench.store.folder()).unwrap();
    bench.store.listen();
    for size in [3, 4] {
        // What the listening itself told as it began.
        std::thread::sleep(Duration::from_millis(300));
        bench.inbox.take().clear();
        crate::stored::write(bench.store.folder(), &Named { size }).unwrap();
        assert!(bench.inbox.wait_until(Instant::now() + Duration::from_secs(10)), "{size}");
        let told = bench.inbox.take();
        assert!(told.iter().all(|event| matches!(event, Event::StoredTouched)));
        bench.store.look();
        bench.store.turn(0);
        assert!(bench.inbox.wait_until(Instant::now() + Duration::from_secs(10)));
        let told =
            bench.inbox.take().into_iter().any(|event| {
                matches!(event, Event::Stored { written: Ok(Written::Elsewhere(_)), .. })
            });
        assert!(told, "{size}");
        bench.store.wrote(bench.file, Ok(Written::AsItWas));
    }
}

/// [`Prefs`] by the name that the bench keeps them under.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(name = "prefs")]
struct Named {
    size: u16,
}

#[test]
fn a_write_waits_for_another_program_s_to_end() {
    let folder = Folder::new();
    let mut bench = Bench::new(&folder, "data");
    let held = held::hold(bench.store.folder()).unwrap();
    assert!(held.is_some());
    bench.set(1, 0);
    bench.store.turn(millis(500));
    assert!(!bench.inbox.wait_until(Instant::now() + Duration::from_millis(200)));
    assert_eq!(bench.text(), "");
    drop(held);
    assert!(bench.end_write());
    assert_eq!(bench.text(), "size = 1\n");
}

#[test]
fn a_change_during_a_write_is_written_after_it() {
    let folder = Folder::new();
    let mut bench = Bench::new(&folder, "data");
    bench.set(1, 0);
    bench.store.turn(millis(500));
    assert!(bench.is_writing());
    bench.set(2, millis(600));
    bench.store.turn(millis(2_000));
    assert_eq!(bench.store.wake_in(millis(2_000)), None, "one write of a file at a time");
    assert!(bench.end_write());
    assert!(!bench.is_writing());
    bench.store.turn(millis(2_000));
    assert!(bench.end_write());
    assert_eq!(bench.text(), "size = 2\n");
}

#[test]
fn a_failed_write_is_told_and_tried_again() {
    let folder = Folder::new();
    // A file where the data folder should be: no write can succeed.
    fs::write(folder.0.join("data"), "").unwrap();
    let mut bench = Bench::new(&folder, "data");
    bench.set(1, 0);
    bench.store.turn(millis(500));
    assert!(!bench.end_write());
    let notices = bench.store.take_notices();
    assert!(matches!(&notices[..], [Notice::Failing(_)]), "{notices:?}");

    // Every 30 seconds.
    bench.store.turn(millis(600));
    assert_eq!(bench.store.wake_in(millis(600)), Some(Duration::from_secs(30)));
    bench.store.turn(millis(30_600));
    assert!(!bench.end_write());

    // At the next change.
    bench.store.turn(millis(30_600));
    bench.set(2, millis(31_000));
    bench.store.turn(millis(31_500));
    assert!(!bench.end_write());

    // When the person asks, and then it goes well.
    fs::remove_file(folder.0.join("data")).unwrap();
    bench.store.try_again();
    bench.store.turn(millis(31_600));
    assert!(bench.end_write());
    assert_eq!(bench.text(), "size = 2\n");
    assert_eq!(bench.store.take_notices().last(), Some(&Notice::Written));
    bench.store.turn(millis(31_700));
    assert_eq!(bench.store.wake_in(millis(31_700)), None);
}

#[test]
fn quitting_writes_at_once_and_does_not_try_a_failure_again() {
    let folder = Folder::new();
    let mut bench = Bench::new(&folder, "data");
    bench.set(1, 0);
    assert_eq!(bench.store.left(), 0, "a write that waits for its time holds nothing up");
    bench.store.quit();
    assert_eq!(bench.store.left(), 1);
    bench.store.turn(millis(1));
    assert!(bench.end_write());
    assert_eq!((bench.text().as_str(), bench.store.left()), ("size = 1\n", 0));

    fs::write(folder.0.join("full"), "").unwrap();
    let mut bench = Bench::new(&folder, "full");
    bench.set(1, 0);
    bench.store.quit();
    bench.store.turn(millis(1));
    assert!(!bench.end_write());
    bench.store.turn(millis(2));
    assert_eq!((bench.store.left(), bench.store.wake_in(millis(2))), (0, None));
}

#[test]
fn a_failure_that_waits_is_tried_once_more_as_the_app_quits() {
    let folder = Folder::new();
    fs::write(folder.0.join("data"), "").unwrap();
    let mut bench = Bench::new(&folder, "data");
    bench.set(1, 0);
    bench.store.turn(millis(500));
    assert!(!bench.end_write());
    fs::remove_file(folder.0.join("data")).unwrap();
    bench.store.quit();
    bench.store.turn(millis(501));
    assert!(bench.end_write());
    assert_eq!((bench.text().as_str(), bench.store.left()), ("size = 1\n", 0));
}

#[test]
fn a_value_with_no_form_fails_as_a_write_does() {
    let folder = Folder::new();
    let inbox = Arc::<Inbox>::default();
    let mut store = Store::new(folder.0.clone(), Arc::clone(&inbox));
    let disk = store.disk("prefs");
    let none = || -> Encode { Box::new(|| Tree::of(&Some(None::<u8>))) };
    let file = store.keep(disk, TypeId::of::<()>(), none, |_| None);
    store.changed(file);
    store.quit();
    store.turn(0);
    assert!(inbox.wait_until(Instant::now() + Duration::from_secs(60)));
    let events: Vec<_> = inbox.take().into();
    assert!(matches!(
        &events[..],
        [Event::Stored { written: Err(error), .. }] if error.kind() == FileErrorKind::Other
    ));
}
