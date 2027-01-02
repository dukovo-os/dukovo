// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines that apps add for folders that hold a certain entry, in the
//! menu of such a folder.

use file_kit::opening::Table;
use launchers::openers::{APP, HOLDS, Opener, Openers};

use super::*;

/// The home, in which the apps add "Its History" for what holds `.git`.
fn project() -> (Scratch, TestApp) {
    let home = home();
    home.folder("documents/letters/.git");
    let line = Opener {
        launcher: "org.example.log/main@file-history".into(),
        key: None,
        name: "Its History".into(),
        change: false,
        terminal: false,
        step: None,
        related: vec![format!("{HOLDS}.git"), format!("{APP}Log")],
    };
    let folders =
        Openers { kind: "inode/directory".into(), words: "Folder".into(), apps: [line].into() };
    let common = home.common().with_openers(Table::of(Vec::new(), []).with_lines(vec![folders]));
    let app = atlas_of(common, Where::Folder(home.path("documents")));
    (home, app)
}

#[test]
fn a_folder_that_holds_the_entry_has_the_line_and_another_has_not() {
    let (_home, mut app) = project();
    app.right_click(Role::Row, "work");
    assert!(!app.has(Role::MenuItem, "Its History"));
    app.press("Escape");
    app.right_click(Role::Row, "letters");
    assert_eq!(app.find(Role::MenuItem, "Its History").description(), "Log");
    app.settle();
    app.find(Role::Menu, "").snapshot("folder-line");
}
