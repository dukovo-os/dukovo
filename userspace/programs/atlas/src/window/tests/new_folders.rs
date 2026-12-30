// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The word "new" on a folder that came to the home, and the name of a folder
//! that the person makes.

use std::sync::mpsc;

use file_kit::work::Docd;
use file_work::ask::{Ask, Work};
use file_work::plan::Act;
use file_work::testing::done;

use super::*;

#[test]
fn a_folder_that_came_to_the_home_is_marked_until_somebody_goes_to_it() {
    let home = home();
    let mut app = atlas(&home, "");
    wait_for(&mut app, "no folder", |app| app.has(Role::TreeItem, "Music"));
    assert_eq!(app.find(Role::TreeItem, "Music").description(), "");
    home.folder("code");
    wait_for(&mut app, "it does not show", |app| app.has(Role::TreeItem, "code"));
    app.check_accessibility();
    assert_eq!(app.find(Role::TreeItem, "code").description(), "new");
    app.find(Role::TreeItem, "code").snapshot("folder-new");
    app.click(Role::TreeItem, "code");
    wait_for(&mut app, "it stays where it was", |app| title(app) == "code");
    assert_eq!(app.find(Role::TreeItem, "code").description(), "");
}

#[test]
fn a_folder_that_is_made_while_a_menu_is_open_is_named_once_the_menu_is_gone() {
    let home = home();
    let (answer, answered) = mpsc::channel();
    let docd = Played::new(&home, move |ask| {
        let Ask::Do(Work { act: Act::MakeFolder, items, .. }) = ask else { return Vec::new() };
        let made = items.items[0].to.clone().unwrap();
        fs::create_dir(&made).unwrap();
        answered.recv_timeout(PATIENCE).unwrap();
        vec![done(Some(1), vec![made])]
    });
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    let mut app = atlas_of(common, Where::Folder(home.path("music")));
    app.press("ctrl+shift+n");
    app.press("shift+F10");
    assert!(app.has(Role::MenuItem, "New"), "no menu opens");
    answer.send(()).unwrap();
    wait_for(&mut app, "no folder shows", |app| app.has(Role::Row, "New folder"));
    // The answer comes on a thread of its own.
    for _ in 0..30 {
        thread::sleep(Duration::from_millis(10));
        app.settle();
    }
    app.press("Escape");
    wait_for(&mut app, "it is given no name", |app| {
        app.focused().is_some_and(|field| field.value() == "New folder")
    });
}
