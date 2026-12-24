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
    // It is the fifth from the end, before the favorites and what every
    // menu ends with.
    for _ in 0..5 {
        app.press("up");
    }
    let is_there = app.focused().is_some_and(|line| line.text() == "Copy path");
    app.press("escape");
    is_there
}

/// Whether what has the keyboard is a row as wide as its list.
fn is_row(app: &mut TestApp) -> bool {
    app.focused().and_then(|item| item.place()).is_some_and(|[_, _, width, _]| width > 400)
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
    let folder = home.path("documents");
    let own =
        serde_json::json!({"folders": [{"path": folder, "look": "large-icons", "by": "name"}]});
    home.write(views::FILE, &own.to_string());
    let mut app = atlas(&home, "documents");
    app.press("home");
    assert!(!is_row(&mut app), "the folder has icons");
    home.write(views::FILE, r#"{"folders": []}"#);
    wait_for(&mut app, "it keeps the view", |app| {
        app.press("home");
        is_row(app)
    });
}
