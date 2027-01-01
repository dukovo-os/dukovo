// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tabs that are dragged, take files and come back.

use dukui::testing::Ending;
use file_kit::work::Docd;
use file_work::ask::{Ask, Work};
use file_work::plan::Act;
use file_work::testing::done;

use super::*;
use crate::app::app as atlas_app;

/// Where the tab `name` begins.
fn left_of(app: &mut TestApp, name: &str) -> i32 {
    app.find(Role::Tab, name).place().unwrap()[0]
}

/// The tabs `names` of the window that is driven, from the first.
fn row<'a>(app: &mut TestApp, names: [&'a str; 2]) -> [&'a str; 2] {
    let [first, second] = names;
    if left_of(app, first) < left_of(app, second) { names } else { [second, first] }
}

/// Opens a tab at the folder `at` of the home.
fn open_tab(app: &mut TestApp, at: &str) {
    app.press("ctrl+t");
    app.press("ctrl+l");
    app.type_text(at);
    app.press("Enter");
    app.settle();
}

/// Atlas at the letters, with a second tab at the work.
fn two_tabs(home: &Scratch) -> (TestApp, Played) {
    let docd = Played::new(home, |ask| match ask {
        Ask::Do(_) => vec![done(None, Vec::new())],
        _ => Vec::new(),
    });
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    let mut app = atlas_of(common, Where::Folder(home.path("documents/letters")));
    open_tab(&mut app, "~/documents/work");
    (app, docd)
}

#[test]
fn a_tab_is_dragged_to_another_place_in_the_row() {
    let home = home();
    let (mut app, _docd) = two_tabs(&home);
    assert_eq!(row(&mut app, ["letters", "work"]), ["letters", "work"]);
    app.drag((Role::Tab, "work"), (Role::Tab, "letters"));
    app.settle();
    assert_eq!(row(&mut app, ["letters", "work"]), ["work", "letters"]);
    assert_eq!(app.windows(), 1);
}

#[test]
fn the_menu_of_a_tab_moves_it_along_the_row() {
    let home = home();
    let (mut app, _docd) = two_tabs(&home);
    app.right_click(Role::Tab, "work");
    app.click(Role::MenuItem, "Move to the left");
    app.settle();
    assert_eq!(row(&mut app, ["letters", "work"]), ["work", "letters"]);
}

#[test]
fn a_tab_let_go_off_the_window_has_a_window_of_its_own() {
    let home = home();
    let (mut app, _docd) = two_tabs(&home);
    let [x, y, width, height] = app.find(Role::Tab, "work").place().unwrap();
    let from = (f64::from(x + width / 2), f64::from(y + height / 2));
    app.drag_by(from, Vector::new(0.0, -200.0));
    app.settle();
    assert_eq!(app.windows(), 2);
    assert_eq!(app.window(1).title().replace(['\u{2068}', '\u{2069}'], ""), "work");
}

#[test]
fn a_tab_is_dragged_into_another_window() {
    let home = home();
    let (mut app, _docd) = two_tabs(&home);
    open_tab(&mut app, "~/music");
    app.right_click(Role::Tab, "Music");
    app.click(Role::MenuItem, "Move to a new window");
    app.settle();
    assert_eq!(app.windows(), 2);
    let _ = app.window(1);
    open_tab(&mut app, "~/documents");
    let _ = app.window(0);
    app.drag_to_window((Role::Tab, "work"), 1, (Role::Tab, "Documents"));
    app.settle();
    assert_eq!(row(&mut app, ["work", "Documents"]), ["work", "Documents"]);
    let _ = app.window(0);
    app.settle();
    app.expect_none(Role::Tab, "work");
}

#[test]
fn files_dropped_on_a_tab_go_to_its_folder() {
    let home = home();
    let (mut app, docd) = two_tabs(&home);
    app.click(Role::Tab, "letters");
    app.settle();
    // A press on a row that is not chosen draws a frame.
    app.click(Role::Row, "anna.txt");
    app.advance(Duration::from_secs(1));
    app.drag((Role::Row, "anna.txt"), (Role::Tab, "work"));
    app.settle();
    let (act, to) = loop {
        if let Ask::Do(Work { act, items, .. }) = docd.asked() {
            break (act, items.items[0].to.clone());
        }
    };
    assert_eq!(act, Act::Move);
    assert_eq!(to, Some(home.path("documents/work/anna.txt")));
}

#[test]
fn files_brought_from_outside_to_a_tab_go_to_its_folder() {
    let home = home();
    let (mut app, docd) = two_tabs(&home);
    app.drop_files((Role::Tab, "letters"), &[home.path("documents/plan.txt")]);
    app.settle();
    let (act, to) = loop {
        if let Ask::Do(Work { act, items, .. }) = docd.asked() {
            break (act, items.items[0].to.clone());
        }
    };
    assert_eq!(act, Act::Copy);
    assert_eq!(to, Some(home.path("documents/letters/plan.txt")));
}

#[test]
fn a_window_comes_back_with_its_tabs_and_halves() {
    let home = home();
    let common = home.common();
    let mut app = TestApp::new(atlas_app(move || common));
    app.resize(1280, 760);
    app.settle();
    open_tab(&mut app, "~/documents/letters");
    app.press("ctrl+\\");
    app.press("ctrl+l");
    app.type_text("~/documents/work");
    app.press("Enter");
    app.settle();
    open_tab(&mut app, "~/music");
    app.right_click(Role::Tab, "Music");
    app.click(Role::MenuItem, "Pin");
    app.settle();
    fs::remove_dir(home.path("music")).unwrap();
    let common = home.common();
    let mut app = app.restarted(Ending::SignOut, atlas_app(move || common));
    app.resize(1280, 760);
    app.settle();
    assert_eq!(app.windows(), 1);
    // The pinned one stands first and is in use, gone as its folder is.
    assert!(app.find(Role::Tab, "Music").is_selected());
    app.expect(Role::Heading, "This folder was deleted or moved");
    // The side in use names the tab.
    app.click(Role::Tab, "work");
    app.settle();
    app.expect(Role::Row, "anna.txt");
    app.expect(Role::Row, "budget.txt");
}
