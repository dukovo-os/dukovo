// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! F2 on what is chosen: the field for another name in its row, the
//! question before a folder that programs look for gets one, and none where
//! nothing can have another name.

use file_kit::work::Docd;
use file_work::ask::{Answer, Ask, Trashed, Work};
use file_work::plan::Act;
use file_work::said::Group;
use file_work::testing::done;

use super::*;

#[test]
fn a_folder_that_programs_look_for_is_asked_about_once_its_new_name_is_typed() {
    let home = home();
    let docd = Played::new(&home, |ask| match ask {
        Ask::Do(_) => vec![done(None, Vec::new())],
        _ => Vec::new(),
    });
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    let mut app = atlas_of(common, Where::Folder(home.path("")));
    while docd.asked_yet().is_some() {}
    let work = || {
        std::iter::from_fn(|| docd.asked_yet()).find_map(|ask| match ask {
            Ask::Do(work) => Some(work),
            _ => None,
        })
    };
    for answer in ["Cancel", "Rename it"] {
        // Not a double click with the one before.
        app.advance(Duration::from_secs(1));
        app.click(Role::Row, "Documents");
        app.press("f2");
        app.type_text("papers");
        app.press("enter");
        app.settle();
        app.expect(Role::AlertDialog, "Rename this folder?");
        assert!(work().is_none(), "it is asked first");
        app.click(Role::Button, answer);
        app.settle();
    }
    let Work { act, items, .. } = work().expect("docd is asked");
    let item = &items.items[0];
    assert_eq!((act, &item.path), (Act::Rename, &home.path("documents")));
    assert_eq!(item.to, Some(home.path("papers")));
}

#[test]
fn every_view_has_a_field_for_a_name() {
    let home = home();
    for look in 1..=9 {
        let mut app = atlas(&home, "documents");
        app.press(&format!("ctrl+{look}"));
        app.settle();
        app.press("p");
        app.press("f2");
        app.settle();
        assert_eq!(app.find(Role::TextField, "Rename").value(), "plan.txt", "Ctrl+{look}");
    }
}

#[test]
fn what_is_in_the_trash_keeps_its_name() {
    let home = home();
    let thrown = Trashed {
        at: "/trash/plan.txt".into(),
        from: Some(home.path("documents/plan.txt")),
        when: Some("2020-02-01T10:00:00".into()),
        until: None,
        folder: false,
        size: 5,
        drive: "/".into(),
    };
    let docd = Played::new(&home, move |ask| match ask {
        Ask::Trash => {
            vec![Answer::Trashed(Group { rows: vec![thrown.clone()], more: false })]
        }
        _ => Vec::new(),
    });
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    let mut app = atlas_of(common, Where::Trash);
    wait_for(&mut app, "what is in the Trash", |app| app.has(Role::Row, "plan.txt"));
    app.click(Role::Row, "plan.txt");
    app.press("f2");
    app.settle();
    app.expect_none(Role::TextField, "Rename");
}
