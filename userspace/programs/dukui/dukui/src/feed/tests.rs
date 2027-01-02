// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A feed of files by name or by size, told of by batches.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::{Changes, Feed};
use crate::access::Role;
use crate::testing::TestApp;
use crate::{Attributes, Commands, Component, Cx, Element, IntoElement, Text, list, text};

#[derive(Clone, Debug, PartialEq)]
enum Told {
    Changes(Changes<u32, File>),
    /// The largest first, without those that are empty.
    BySize,
    Clear,
    /// A thread tells this many files.
    Read(u32),
}

impl Commands for Told {
    fn id(&self) -> &'static str {
        "files.told"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

struct File {
    bytes: u64,
}

thread_local! {
    /// The keys shown, in order, and how many rows there are.
    static SHOWN: RefCell<(Vec<u32>, usize)> = const { RefCell::new((Vec::new(), 0)) };
    /// How many keys were shown that had no row.
    static WITHOUT: Cell<usize> = const { Cell::new(0) };
}

struct Folder {
    files: Feed<u32, File, (u64, u32)>,
    /// How often a sort key was asked for.
    asked: Arc<AtomicUsize>,
}

impl Folder {
    fn new() -> Folder {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let files = Feed::new(move |name: &u32, _: &File| {
            count.fetch_add(1, Ordering::Relaxed);
            Some((0, *name))
        });
        Folder { files, asked }
    }
}

impl Component for Folder {
    type Command = Told;

    fn view(&self) -> Element<Told> {
        let keys = self.files.keys();
        WITHOUT.set(keys.iter().filter(|key| self.files.get(key).is_none()).count());
        SHOWN.set((keys.iter().copied().collect(), self.files.len()));
        list(
            |folder: &Folder| folder.files.keys(),
            |folder: &Folder, name: &u32| {
                text(format!("{name}: {}", folder.files.get(name).map_or(0, |file| file.bytes)))
            },
        )
        .accessible_name(Text::verbatim("Files"))
        .into_element()
    }

    fn run(&mut self, command: Told, cx: &mut Cx<Folder>) {
        match command {
            Told::Changes(changes) => self.files.take(&changes, cx),
            Told::BySize => self.files.sort_by(
                |name, file: &File| (file.bytes > 0).then_some((u64::MAX - file.bytes, *name)),
                cx,
            ),
            Told::Clear => self.files.clear(),
            Told::Read(count) => {
                let sender = Mutex::new(cx.sender());
                let read = std::thread::spawn(move || {
                    for part in 0..count.div_ceil(100) {
                        let names = part * 100..(part * 100 + 100).min(count);
                        let files = names.map(|name| (name, File { bytes: 1 })).collect();
                        let sender = sender.lock().expect("no thread panicked");
                        sender.send(Told::Changes(files));
                    }
                });
                read.join().expect("the thread ends");
            }
        }
    }
}

fn shown() -> Vec<u32> {
    SHOWN.with_borrow(|(keys, _)| keys.clone())
}

fn files(names: impl IntoIterator<Item = u32>) -> Told {
    let bytes = |name: u32| u64::from(name * 7 % 100);
    Told::Changes(names.into_iter().map(|name| (name, File { bytes: bytes(name) })).collect())
}

fn app() -> (TestApp, Arc<AtomicUsize>) {
    let folder = Folder::new();
    let asked = Arc::clone(&folder.asked);
    let mut app = TestApp::showing(folder);
    app.expect(Role::List, "Files");
    (app, asked)
}

#[test]
fn rows_are_put_in_their_places_as_they_come_change_and_go() {
    let (mut app, _) = app();
    app.run(files([3, 1, 2]));
    assert_eq!(shown(), [1, 2, 3]);
    let mut changes = Changes::new();
    changes.remove(2);
    changes.put(0, File { bytes: 5 });
    changes.put(3, File { bytes: 9 });
    app.run(Told::Changes(changes));
    assert_eq!(shown(), [0, 1, 3]);
    app.expect(Role::ListItem, "3: 9");
}

#[test]
fn another_order_sorts_all_and_leaves_out_what_it_gives_no_key() {
    let (mut app, _) = app();
    app.run(files([100, 1, 2, 3]));
    app.run(Told::BySize);
    assert_eq!(shown(), [3, 2, 1]);
    assert_eq!(SHOWN.with_borrow(|(_, rows)| *rows), 4, "the empty file is there and not shown");
    app.run(Told::Clear);
    assert_eq!(shown(), [0; 0]);
}

#[test]
fn a_change_of_a_large_feed_costs_what_changed() {
    let (mut app, asked) = app();
    app.run(files(0..50_000));
    app.settle();
    assert_eq!(shown().len(), 50_000);
    asked.store(0, Ordering::Relaxed);
    app.run(files(100..400));
    assert_eq!(asked.load(Ordering::Relaxed), 300);
}

#[test]
fn each_key_shown_has_a_row_while_many_changes_are_sorted_on_the_pool() {
    let (mut app, _) = app();
    app.run(files(0..5_000));
    app.settle();
    let mut changes = Changes::new();
    (0..2_000).for_each(|name| changes.remove(name));
    (6_000..7_000).for_each(|name| changes.put(name, File { bytes: 1 }));
    app.run(Told::Changes(changes));
    assert_eq!(WITHOUT.get(), 0);
    app.settle();
    assert_eq!(WITHOUT.get(), 0);
    assert!(shown().into_iter().eq((2_000..5_000).chain(6_000..7_000)));
}

#[test]
fn a_thread_of_the_app_s_tells_the_rows_by_its_sender() {
    let (mut app, _) = app();
    app.run(Told::Read(2_050));
    app.settle();
    assert!(shown().into_iter().eq(0..2_050));
}

#[test]
fn a_recording_holds_the_changes_in_their_order() {
    let mut told = Changes::new();
    told.put(1, 20);
    told.remove(3);
    let written = serde_json::to_string(&told).unwrap();
    assert_eq!(written, "[[1,20],[3,null]]");
    let read: Changes<u32, u32> = serde_json::from_str(&written).unwrap();
    assert_eq!(serde_json::to_string(&read).unwrap(), written);
}
