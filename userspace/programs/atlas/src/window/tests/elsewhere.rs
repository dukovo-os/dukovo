// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Settings changes of Atlas while a window of it is open.

use dukui::access::Role;
use dukui::testing::TestApp;
use file_kit::views;
use settings_file::desktop;

use super::{atlas, home, wait_for};

/// Whether the menu of the row in use has a line to copy its path.
fn copies_path(app: &mut TestApp) -> bool {
    app.press("shift+f10");
    // More steps than the menu has lines.
    let is_there = (0..30).any(|_| {
        app.press("up");
        app.focused().is_some_and(|line| line.text() == "Copy path")
    });
    app.press("escape");
    is_there
}

#[test]
fn a_menu_has_no_line_that_the_person_took_out_of_it() {
    let home = home();
    let mut app = atlas(&home, "documents");
    app.click(Role::Row, "plan.txt");
    assert!(copies_path(&mut app));
    home.write(desktop::PERSONAL, r#"{"menus": {"hidden": {"file": ["copy-path"]}}}"#);
    wait_for(&mut app, "the line is still there", |app| !copies_path(app));
    app.press("shift+f10");
    app.expect_none(Role::MenuItem, "Copy path");
}

#[test]
fn an_open_window_has_the_first_view_again_when_the_views_are_forgotten_elsewhere() {
    let home = home();
    let mut app = atlas(&home, "documents");
    app.press("ctrl+l");
    app.type_text(&home.path("documents/letters"));
    app.press("enter");
    app.settle();
    app.expect(Role::Row, "anna.txt");
    app.press("ctrl+1");
    app.expect_none(Role::ColumnHeader, "Name");
    // The keyboard is with the window of Settings.
    app.window(0).set_focused(false);
    wait_for(&mut app, "it keeps the view", |app| {
        home.write(views::FILE, r#"{"folders": []}"#);
        app.has(Role::ColumnHeader, "Name")
    });
    app.window(0).set_focused(true);
    // It comes back to the files and not to the header above them.
    app.press("a");
    assert_eq!(app.focused().map(|row| row.text()).as_deref(), Some("anna.txt"));
}

#[test]
#[should_panic(expected = "window.merge-all-windows does not run: nothing here handles it")]
fn two_windows_of_atlas_are_no_tabs_of_one_frame() {
    let home = home();
    let mut app = atlas(&home, "documents");
    app.press("ctrl+n");
    assert_eq!(app.windows(), 2);
    app.run_standard(dukui::Standard::MergeAllWindows);
}
