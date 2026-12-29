// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When the drives are asked for their free room: nothing tells of it when
//! that changes, and a window at rest asks nothing.

use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use file_kit::drives::{Drives, Room, Source};

use super::*;
use crate::commands::AtlasCommand;

#[test]
fn the_free_room_is_asked_for_again_whenever_a_file_comes_in_the_folder() {
    /// The folder with the files, and how many were in it when the room was
    /// asked for last.
    static LETTERS: OnceLock<String> = OnceLock::new();
    static SEEN: AtomicUsize = AtomicUsize::new(0);
    let room = |_: &Path| {
        let there = fs::read_dir(LETTERS.get()?).ok()?.count();
        SEEN.store(there, Ordering::Relaxed);
        Some(Room { free: 1, total: 2 })
    };
    let home = home();
    let letters = LETTERS.get_or_init(|| home.path("documents/letters"));
    let list = home.path("drives.json").into();
    let common = home.common().with_drives(Drives::from_source(Source { list, me: 0, room }));
    let mut app = atlas_of(common, Where::Folder(home.path("documents/letters")));
    app.expect(Role::Row, "anna.txt");
    // What asked as the window opened can account for the first ones, and
    // for no more.
    for (name, all) in ["carl.txt", "dora.txt", "emil.txt", "fay.txt"].iter().zip(4..) {
        fs::write(format!("{letters}/{name}"), "Dear").unwrap();
        wait_for(&mut app, name, |_| SEEN.load(Ordering::Relaxed) == all);
    }
}

#[test]
fn the_free_room_is_asked_for_again_whenever_somebody_looks_at_the_drives() {
    /// What another program left free, and what Atlas was told last.
    static FREE: AtomicU64 = AtomicU64::new(0);
    static TOLD: AtomicU64 = AtomicU64::new(0);
    let room = |_: &Path| {
        let free = FREE.load(Ordering::Relaxed);
        TOLD.store(free, Ordering::Relaxed);
        Some(Room { free, total: 100 })
    };
    let home = home();
    let list = home.path("drives.json").into();
    let common = home.common().with_drives(Drives::from_source(Source { list, me: 0, room }));
    let mut app = atlas_of(common, Where::Computer);
    app.run(AtlasCommand::OpenTab(Where::Computer));
    let mut told_after = |what, look: fn(&mut TestApp)| {
        // What asked before can account for the first answer, and for no more.
        for _ in 0..3 {
            let free = FREE.fetch_add(1, Ordering::Relaxed) + 1;
            look(&mut app);
            wait_for(&mut app, what, |_| TOLD.load(Ordering::Relaxed) == free);
        }
    };
    told_after("the drives in another tab", |app| app.press("ctrl+tab"));
    told_after("the properties of a drive", |app| {
        app.click(Role::GridCell, "Main disk");
        app.press("alt+enter");
        app.window(1);
        app.press("escape");
        // The next click is one of its own, not the second of a double click.
        app.advance(Duration::from_secs(1));
    });
    told_after("the person came back", TestApp::go_and_come_back);
}

#[test]
fn the_top_of_the_main_disk_has_its_room_in_the_line_under_its_name() {
    let room = |_: &Path| Some(Room { free: 198_000_000_000, total: 476_000_000_000 });
    let home = home();
    let list = home.path("drives.json").into();
    let common = home.common().with_drives(Drives::from_source(Source { list, me: 0, room }));
    let mut app = atlas_of(common, Where::Folder("/".into()));
    app.find_containing(Role::Label, "items · 198 GB free of 476 GB");
    app.expect(Role::ColumnHeader, "Kind");
    app.expect_none(Role::ColumnHeader, "Changed");
}

#[test]
fn the_room_on_a_drive_shows_as_a_bar_in_the_sidebar() {
    let room = |_: &Path| Some(Room { free: 198_000_000_000, total: 476_000_000_000 });
    let home = home();
    let list = home.path("drives.json").into();
    let common = home.common().with_drives(Drives::from_source(Source { list, me: 0, room }));
    let mut app = atlas_of(common, Where::Folder(home.path("documents")));
    app.find(Role::TreeItem, "Main disk").snapshot("drive-in-sidebar");
}
