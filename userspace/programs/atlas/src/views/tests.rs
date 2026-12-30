// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The views beside each other: what a change from one to another keeps,
//! how each lays its files out, and what their folders are called.

use std::time::Instant;

use dukui::access::Role;
use dukui::layout::Vector;
use dukui::prelude::*;
use dukui::testing::TestApp;
use file_kit::places::Where;

use crate::kept::Kept;
use crate::pane::Left;
use crate::pictured::Pictured;
use crate::scratch::Scratch;
use crate::window::Atlas;

/// The keys of the views, and what their rows are to a reader.
const VIEWS: [(&str, Role); 8] = [
    ("Ctrl+1", Role::GridCell),
    ("Ctrl+2", Role::GridCell),
    ("Ctrl+3", Role::GridCell),
    ("Ctrl+4", Role::GridCell),
    ("Ctrl+5", Role::GridCell),
    ("Ctrl+6", Role::Row),
    ("Ctrl+7", Role::GridCell),
    ("Ctrl+8", Role::ListItem),
];

/// A home whose documents are `count` files.
fn home(count: usize) -> Scratch {
    let home = Scratch::new();
    for n in 0..count {
        home.write(&format!("documents/n{n:03}.txt"), "");
    }
    for folder in ["code", "documents", "downloads", "music"] {
        home.folder(folder);
    }
    home.write("downloads/music/a.txt", "");
    home.write("videos", "a file, and no place");
    home
}

/// Atlas at the folder `at` in `home`.
fn atlas(home: &Scratch, at: &str) -> TestApp {
    let common = home.common();
    let at = Where::Folder(home.path(at));
    let app = App::new("org.dukovo.atlas.test")
        .model_with(move || common)
        .model_with(|| Pictured::new(Shared::of_app()))
        .model_with(Kept::default)
        .window(move || Atlas::at(at.clone(), Left::default()).window());
    let mut app = TestApp::new(app);
    app.resize(1000, 640);
    app.settle();
    app
}

/// Where the row `name` is, whose role is `role`.
fn place(app: &mut TestApp, role: Role, name: &str) -> [i32; 4] {
    app.find(role, name).place().expect("the row has a place")
}

/// The top of the rows in Details: the end of the header of its columns.
fn top_in_details(app: &mut TestApp) -> i32 {
    let [_, y, _, height] = app.find(Role::ColumnHeader, "Name").place().expect("the header shows");
    y + height
}

/// Shows the view whose key is `view`.
fn show(app: &mut TestApp, view: &str) {
    app.press(view);
    app.settle();
}

/// Waits until all 300 files are read and in the order of their names, which
/// is made beside the window: until then the list keeps the file at its top
/// there while others come in above it, so its place is no measure.
fn whole(app: &mut TestApp) {
    app.expect(Role::Label, "300 items");
    let begun = Instant::now();
    app.press("End");
    while !app.has(Role::Row, "n299.txt") || !app.has(Role::Row, "n290.txt") {
        assert!(begun.elapsed() < Duration::from_secs(10), "the files are not in order");
        std::thread::sleep(Duration::from_millis(5));
        app.press("End");
    }
    app.press("Home");
    app.settle();
    app.expect(Role::Row, "n000.txt");
}

#[test]
fn a_list_at_its_top_is_at_the_top_in_every_view() {
    let home = home(300);
    let mut app = atlas(&home, "documents");
    app.expect(Role::Row, "n000.txt");
    let top = top_in_details(&mut app);
    let header = app.find(Role::ColumnHeader, "Name").place().expect("the header shows")[3];
    for (view, role) in VIEWS.into_iter().chain(VIEWS.into_iter().rev()) {
        show(&mut app, view);
        let [_, y, ..] = place(&mut app, role, "n000.txt");
        assert!(y >= top - header, "{view}: the first file is cut, {y}");
    }
}

#[test]
fn a_chosen_file_stays_in_sight_in_every_view() {
    let home = home(300);
    let mut app = atlas(&home, "documents");
    app.expect(Role::Row, "n000.txt");
    app.press("End");
    app.settle();
    for (view, role) in VIEWS {
        show(&mut app, view);
        let file = app.find(role, "n299.txt");
        assert!(file.is_selected(), "{view}");
        let [_, y, _, height] = file.place().expect("it has a place");
        assert!(y + height <= 640, "{view}: the file ends at {}", y + height);
    }
}

#[test]
fn the_first_file_in_sight_is_the_first_in_the_next_view() {
    let home = home(300);
    let mut app = atlas(&home, "documents");
    whole(&mut app);
    show(&mut app, "Ctrl+8");
    // A little lower than the list, so the end of a file shows above it.
    let [_, y, _, height] = place(&mut app, Role::ListItem, "n000.txt");
    let [_, top, ..] = place(&mut app, Role::List, "Documents");
    app.scroll(Role::ListItem, "n002.txt", Vector::new(0.0, 1_000.0));
    app.settle();
    // Counted, not looked for: to look for a file that is far out of sight
    // scrolls to it.
    let first = format!("n{:03}.txt", (1_000 + top - y) / height);
    assert!(place(&mut app, Role::ListItem, &first)[1] <= top, "{first} is not the first");
    show(&mut app, "Ctrl+6");
    let [_, y, _, height] = place(&mut app, Role::Row, &first);
    let under = y - top_in_details(&mut app);
    assert!(under.abs() < height, "{first} is {under} under the header");
}

#[test]
fn icons_stand_apart_evenly_and_small_ones_beside_their_names_line_up() {
    let home = home(4);
    let mut app = atlas(&home, "documents");
    app.expect(Role::Row, "n000.txt");
    let mut apart = |view: &str| {
        show(&mut app, view);
        let cells = (0..4).map(|n| place(&mut app, Role::GridCell, &format!("n{n:03}.txt")));
        let cells: Vec<_> = cells.collect();
        let row: Vec<_> = cells.iter().filter(|cell| cell[1] == cells[0][1]).collect();
        row.windows(2).map(|two| two[1][0] - two[0][0] - two[0][2]).collect::<Vec<_>>()
    };
    let large = apart("Ctrl+1");
    assert!(!large.is_empty(), "two fit");
    assert!(large.iter().all(|gap| (gap - large[0]).abs() <= 1 && *gap < 120), "{large:?}");
    let small = apart("Ctrl+4");
    assert!(small.len() > 1 && small.iter().all(|gap| *gap < 10), "{small:?}");
}

/// The window is as wide as it opens, with more files than it shows, so
/// that a scroll bar takes some of the room too.
#[test]
fn each_of_two_folders_side_by_side_says_when_and_how_large() {
    let home = home(60);
    home.folder("documents/more");
    let mut app = atlas(&home, "documents");
    app.resize(980, 620);
    app.press("ctrl+\\ ctrl+l");
    app.type_text("~/documents/more");
    app.press("Enter");
    app.settle();
    for name in ["Documents", "more"] {
        let mut folder = app.within(Role::Table, name);
        folder.expect(Role::ColumnHeader, "Changed");
        folder.expect(Role::ColumnHeader, "Size");
    }
    app.expect_none(Role::ColumnHeader, "Kind");
}

#[test]
fn the_folders_of_a_home_are_called_by_their_words_in_every_view() {
    let home = home(1);
    let mut app = atlas(&home, "");
    app.expect(Role::Row, "Documents");
    for (view, role) in VIEWS {
        show(&mut app, view);
        for name in ["Documents", "Downloads", "Music", "code", "videos"] {
            app.expect(role, name);
        }
    }
    // A folder of the same name elsewhere is no place.
    drop(app);
    let mut app = atlas(&home, "downloads");
    app.expect(Role::Row, "music");
}
