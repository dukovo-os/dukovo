// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Looking for files in the window: the field, the buttons under it, and
//! the searches that are kept.

use std::sync::{Arc, Mutex};

use file_kit::menus::Does;
use file_kit::search::Finder;
use file_kit::work::Docd;
use file_work::ask::{Answer as Says, Ask as Asks, Trashed};
use file_work::said::Group;
use finding::ask::{Answer, Ask, Done, Find, Inside};
use finding::class::Class;
use finding::lines::Line;
use finding::order::Why;
use finding::question::{Kind, Question};
use finding::testing::{done, findd, row};

use settings_file::files;

use super::*;
use crate::commands::AtlasCommand;

/// What was asked, in its order.
type Asked = Arc<Mutex<Vec<Find>>>;

/// A home with something to find.
fn full_home() -> Scratch {
    let home = home();
    home.write("documents/taxes 2025.pdf", "PDF");
    home.write("documents/taxes 2026.pdf", "PDF");
    home.write("documents/letters/bank.txt", "About the taxes");
    home.write("music/taxman.flac", "FLAC");
    home
}

/// Atlas at `at` in `home` with a findd that has the files above, which
/// notes what it is asked.
fn finds(home: &Scratch, at: &str) -> (TestApp, Asked) {
    let asked = Asked::default();
    let (heard, top) = (Arc::clone(&asked), home.path(""));
    findd(home.path(".find"), move |ask| match ask {
        Ask::Find(find) => {
            heard.lock().unwrap().push(find.clone());
            let (documents, music) = (format!("{top}/documents"), format!("{top}/music"));
            let rows = vec![
                row(&documents, "taxes 2026.pdf", Why::Begins),
                row(&documents, "taxes 2025.pdf", Why::Begins),
                row(&music, "taxman.flac", Why::Begins),
                row(&format!("{documents}/letters"), "bank.txt", Why::Inside),
            ];
            vec![(0, Answer::Found(rows)), done(4)]
        }
        Ask::Lines { paths, .. } => {
            let line = |path: &String| {
                let text = String::from("About the taxes");
                #[expect(clippy::single_range_in_vec_init, reason = "it is one range")]
                path.ends_with("bank.txt").then(|| Line { text, hits: vec![10..13] })
            };
            vec![(0, Answer::Lines(paths.iter().map(line).collect()))]
        }
        _ => Vec::new(),
    });
    let finder = Finder::at(home.path(".find"), home.path(""));
    let common = home.common().finding_with(finder);
    (atlas_of(common, Where::Folder(home.path(at))), asked)
}

/// The names of everything that has a row in the window, the places too.
fn rows(app: &mut TestApp) -> Vec<String> {
    let title = app.window(0).title();
    app.find_containing(Role::Window, &title).items()
}

/// Runs `app` until its window has the row `name`.
fn until_there(app: &mut TestApp, name: &str) {
    wait_for(app, name, |app| rows(app).iter().any(|row| row == name));
}

/// Types `typed` in the field and waits for what is found.
fn look_for(app: &mut TestApp, typed: &str) {
    app.press("Ctrl+F");
    app.press("Ctrl+A");
    app.type_text(typed);
    until_there(app, "bank.txt");
}

#[test]
fn the_largest_files_are_a_press_away_from_what_uses_the_space() {
    let home = full_home();
    let (mut app, asked) = finds(&home, "documents");
    app.expect_none(Role::Button, "Largest files");
    app.run(AtlasCommand::Key(Does::WhatUsesSpace));
    let find = asked_after(&mut app, &asked, (Role::Button, "Largest files"));
    assert_eq!(find.folders, [home.path("documents")]);
    assert!(find.question.is_for_large(), "{:?}", find.question);
    // All rows stand under one heading, by their size.
    app.expect_none(Role::Label, "Below");
}

/// Presses the button `name` and gives what is asked then.
fn asked_after(app: &mut TestApp, asked: &Asked, (role, name): (Role, &str)) -> Find {
    asked.lock().unwrap().clear();
    app.click(role, name);
    wait_for(app, "nothing was asked", |_| !asked.lock().unwrap().is_empty());
    asked.lock().unwrap().pop().unwrap()
}

#[test]
fn what_is_found_shows_with_its_folder_and_the_words_marked() {
    let home = full_home();
    let (mut app, _) = finds(&home, "documents");
    look_for(&mut app, "tax");
    assert_eq!(title(&mut app), "tax, in Documents");
    app.check_accessibility();
}

#[test]
fn each_letter_looks_anew_and_escape_goes_back_to_the_folder() {
    let home = full_home();
    let (mut app, asked) = finds(&home, "documents");
    look_for(&mut app, "tax");
    let typed = asked.lock().unwrap().last().unwrap().clone();
    assert_eq!(typed.question, Question::read("tax"));
    assert_eq!(typed.folders, [home.path("documents")]);
    assert!(app.focused().is_some_and(|field| field.value() == "tax"), "the keyboard stays");
    app.press("Escape");
    until_there(&mut app, "plan.txt");
    assert_eq!(title(&mut app), "Documents");
    // The folder was one step away, however many letters were typed.
    look_for(&mut app, "tax");
    app.press("Alt+Left");
    until_there(&mut app, "plan.txt");
    app.press("Alt+Right");
    until_there(&mut app, "bank.txt");
    // Without any letter there is nothing to look for.
    app.press("Ctrl+F");
    app.press("Ctrl+A");
    app.press("Delete");
    until_there(&mut app, "plan.txt");
}

#[test]
fn enter_goes_to_the_first_that_was_found_and_shows_it_in_its_folder() {
    let home = full_home();
    let (mut app, _) = finds(&home, "music");
    look_for(&mut app, "tax");
    app.press("Enter");
    assert!(app.focused().is_some_and(|row| row.is_selected()));
    app.press("End");
    assert!(app.find(Role::ListItem, "bank.txt").is_selected());
    app.click(Role::Button, "Show in its folder");
    until_there(&mut app, "anna.txt");
    assert_eq!(title(&mut app), "letters");
    assert!(app.find(Role::Row, "bank.txt").is_selected());
}

#[test]
fn the_buttons_say_how_far_and_for_what_it_looks() {
    let home = full_home();
    let (mut app, asked) = finds(&home, "documents");
    look_for(&mut app, "tax");
    assert_eq!(
        asked_after(&mut app, &asked, (Role::ToggleButton, "Home")).folders,
        [home.path("")]
    );
    assert!(title(&mut app).starts_with("tax, in atlas-"));
    assert_eq!(
        asked_after(&mut app, &asked, (Role::ToggleButton, "Inside files")).inside,
        Inside::No
    );
    // A kind is chosen in the menu of its button, which then has it on it.
    app.click(Role::PopupButton, "Kind");
    app.settle();
    asked.lock().unwrap().clear();
    app.click(Role::MenuItem, "Pictures");
    wait_for(&mut app, "nothing was asked", |_| !asked.lock().unwrap().is_empty());
    let find = asked.lock().unwrap().pop().unwrap();
    assert_eq!(find.question.kinds, [Kind::Class(Class::Picture)]);
    // A press on it takes it off again.
    assert_eq!(asked_after(&mut app, &asked, (Role::ToggleButton, "Pictures")).question.kinds, []);
    // What was left out is looked through, too.
    assert!(asked_after(&mut app, &asked, (Role::Button, "Look there too")).hidden);
    app.expect_none(Role::Button, "Look there too");
}

#[test]
fn the_buttons_go_on_in_the_next_line_and_are_not_cut_in_the_largest_text() {
    let home = full_home();
    let (mut app, _) = finds(&home, "documents");
    look_for(&mut app, "tax");
    app.set_text_size(200);
    let buttons = [
        (Role::ToggleButton, "Everywhere"),
        (Role::PopupButton, "Kind"),
        (Role::PopupButton, "Changed"),
        (Role::PopupButton, "Size"),
        (Role::ToggleButton, "Inside files"),
    ];
    let mut widths = |width| {
        app.resize(width, 700);
        app.settle();
        buttons.map(|(role, name)| app.find(role, name).place().unwrap()[2])
    };
    let (narrow, wide) = (widths(760), widths(2400));
    let is_same = |(a, b): (&i32, &i32)| (a - b).abs() <= 1;
    assert!(narrow.iter().zip(&wide).all(is_same), "{narrow:?}, {wide:?}");
}

#[test]
fn a_search_is_kept_among_the_favorites() {
    let home = full_home();
    let (mut app, _) = finds(&home, "documents");
    look_for(&mut app, "tax");
    app.click(Role::Button, "Keep it");
    app.settle();
    assert_eq!(app.find(Role::TextField, "Keep this search").value(), "tax");
    app.type_text("Taxes");
    app.press("Enter");
    until_there(&mut app, "Taxes");
    app.expect_none(Role::Button, "Keep it");
    app.press("Ctrl+F");
    app.press("Escape");
    until_there(&mut app, "plan.txt");
    app.click(Role::TreeItem, "Taxes");
    until_there(&mut app, "bank.txt");
    assert_eq!(title(&mut app), "tax, in Documents");
    app.press("Escape");
    app.right_click(Role::TreeItem, "Taxes");
    app.settle();
    app.click(Role::MenuItem, "Remove from Favorites");
    wait_for(&mut app, "it is still kept", |app| !rows(app).iter().any(|row| row == "Taxes"));
}

#[test]
fn what_was_looked_for_is_offered_again_if_the_person_wants_that() {
    let home = full_home();
    let (mut app, _) = finds(&home, "documents");
    let offers = |app: &mut TestApp| {
        look_for(app, "t");
        app.has(Role::ListItem, "tax")
    };
    look_for(&mut app, "tax");
    app.press("Enter");
    assert!(!offers(&mut app));
    home.write(files::PERSONAL, r#"{"search": {"remember": true}}"#);
    wait_for(&mut app, "it is not remembered", |app| {
        look_for(app, "tax");
        app.press("Enter");
        offers(app)
    });
}

#[test]
fn where_nothing_fits_the_window_says_what_could_be_done() {
    let home = full_home();
    let asked = Asked::default();
    let heard = Arc::clone(&asked);
    findd(home.path(".find"), move |ask| {
        if let Ask::Find(find) = ask {
            heard.lock().unwrap().push(find.clone());
        }
        vec![done(0)]
    });
    let common = home.common().finding_with(Finder::at(home.path(".find"), home.path("")));
    let mut app = atlas_of(common, Where::Folder(home.path("documents")));
    app.press("Ctrl+F");
    app.type_text("taxi");
    wait_for(&mut app, "nothing was asked", |_| !asked.lock().unwrap().is_empty());
    wait_for(&mut app, "it still looks", |app| app.has(Role::Button, "Look everywhere"));
    assert_eq!(asked_after(&mut app, &asked, (Role::Button, "Look everywhere")).folders, ["/"]);
}

#[test]
fn what_was_not_looked_at_is_said_where_nothing_was_found() {
    let home = full_home();
    findd(home.path(".find"), |_| {
        let done =
            Done { unlisted: 1, first_unlisted: Some("/volumes/STICK".into()), ..Done::default() };
        vec![(0, Answer::Done(done))]
    });
    let common = home.common().finding_with(Finder::at(home.path(".find"), home.path("")));
    let mut app = atlas_of(common, Where::Folder(home.path("documents")));
    app.press("Ctrl+F");
    app.type_text("taxi");
    wait_for(&mut app, "it still looks", |app| app.has(Role::Button, "Look everywhere"));
    app.expect(Role::Heading, "Nothing found");
    // Under the heading, and at the foot of the window.
    assert!(app.has(Role::Label, "/volumes/STICK could not be read."));
}

#[test]
fn the_field_leaves_what_fits_of_the_trash() {
    let home = home();
    let thrown = |name: &str| Trashed {
        at: format!("/trash/{name}"),
        from: Some(home.path(name)),
        when: Some("2020-02-01T10:00:00".into()),
        until: None,
        folder: false,
        size: 7,
        drive: "/".into(),
    };
    let rows_of_all = ["taxes.pdf", "old taxes.pdf", "letter.txt"].map(thrown);
    let docd = Played::new(&home, move |ask| match ask {
        Asks::Trash => {
            vec![Says::Trashed(Group { rows: rows_of_all.to_vec(), more: false })]
        }
        _ => Vec::new(),
    });
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    let mut app = atlas_of(common, Where::Trash);
    until_there(&mut app, "letter.txt");
    app.press("Ctrl+F");
    app.type_text("tax");
    app.settle();
    app.expect_none(Role::Row, "letter.txt");
    app.expect(Role::Row, "old taxes.pdf");
    // All of the Trash is emptied, also what is not shown.
    app.click(Role::Button, "Empty the Trash…");
    app.settle();
    app.find_containing(Role::Label, "3 items, ");
    app.press("Escape");
    app.settle();
    app.press("Ctrl+F");
    app.press("End");
    app.type_text("i");
    app.settle();
    app.expect(Role::Heading, "Nothing found");
    app.press("Escape");
    app.settle();
    app.expect(Role::Row, "letter.txt");
}
