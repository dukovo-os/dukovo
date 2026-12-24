// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The chooser, played against a docd that has one program waiting for it.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{Modifiers, TestApp};
use file_work::apps::{Along, Answer, Choose, Choosing, How, Kind, Manage};
use file_work::ask::{self, Ask};

use super::of_number;
use crate::kept::Kept;
use crate::pictured::Pictured;
use crate::scratch::Scratch;
use file_work::testing::Played;

/// The number of the chooser in these tests.
const NUMBER: u64 = 7;
/// The program that asks: a confined one that is not among the apps.
const APP: &str = "org.example.cards";

fn home() -> Scratch {
    let home = Scratch::new();
    for name in ["coast.jpg", "duke.JPG", "fog.png"] {
        home.write(&format!("pictures/{name}"), "a picture");
    }
    home.write("pictures/list.txt", "coast, duke, fog");
    home.folder("pictures/2025");
    home.write("documents/notes.txt", "Milk");
    home.write("documents/readme.md", "Read me");
    home.folder("documents/taxes");
    home
}

fn kind(name: &str, endings: &[&str]) -> Kind {
    Kind { name: name.into(), endings: endings.iter().map(|&ending| ending.to_owned()).collect() }
}

fn pictures() -> Vec<Kind> {
    vec![kind("Pictures", &["jpg", "png"])]
}

fn texts() -> Vec<Kind> {
    vec![kind("Text document", &["txt"]), kind("Markdown", &["md"])]
}

fn asks(how: How, kinds: Vec<Kind>) -> Choosing {
    let choose = Choose { how, kinds, title: None, window: "cards".into(), folder: None };
    Choosing { choose, app: Some(APP.into()), folder: None }
}

/// The chooser that `asked` is for, and the docd behind it.
fn chooser(home: &Scratch, asked: Choosing) -> (TestApp, Played) {
    chooser_with(home, asked, Vec::new())
}

/// The same where `along` goes along with what is chosen.
fn chooser_with(home: &Scratch, asked: Choosing, along: Vec<Along>) -> (TestApp, Played) {
    let docd = Played::new(home, move |ask| match ask {
        Ask::Manage(Manage::Choosing { chooser: NUMBER }) => {
            vec![ask::Answer::App(Answer::Choosing(Box::new(asked.clone())))]
        }
        Ask::Manage(Manage::Along { .. }) => {
            vec![ask::Answer::App(Answer::Along(along.clone()))]
        }
        Ask::Manage(Manage::Chosen { .. }) => vec![ask::Answer::App(Answer::Ok)],
        _ => Vec::new(),
    });
    let common = home.common().served_by(file_kit::work::Docd::new(&docd.socket));
    let app = App::new("org.dukovo.atlas.test")
        .model_with(move || common)
        .model_with(|| Pictured::new(Shared::of_app()))
        .model_with(Kept::default)
        .window(|| of_number(NUMBER).expect("docd has no such chooser"));
    let mut app = TestApp::new(app);
    app.settle();
    (app, docd)
}

/// What the program gets.
fn chosen(docd: &Played) -> Vec<String> {
    loop {
        if let Ask::Manage(Manage::Chosen { chooser: NUMBER, files }) = docd.asked() {
            return files;
        }
    }
}

#[test]
fn one_picture_is_chosen_among_pictures_and_the_program_gets_that_alone() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::One, pictures()));
    app.expect(Role::Heading, "Choose a file");
    app.find(Role::GridCell, "duke.JPG");
    app.expect_none(Role::GridCell, "list.txt");
    assert!(!app.find(Role::Button, "Choose").is_enabled());
    app.find_containing(Role::Label, "gets what you choose and nothing else.");
    app.check_accessibility();

    // A second one takes the place of the first.
    app.click(Role::GridCell, "coast.jpg");
    app.click_with(Role::GridCell, "duke.JPG", Modifiers::CTRL);
    app.settle();
    assert!(!app.find(Role::GridCell, "coast.jpg").is_selected());
    app.find_containing(Role::Label, "org.example.cards gets this one picture and nothing else.");
    app.click(Role::Button, "Choose");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("pictures/duke.JPG")]);
    assert_eq!(app.windows(), 0);
}

#[test]
fn a_folder_is_gone_into_and_a_file_that_is_opened_is_the_choice() {
    let home = home();
    home.write("pictures/2025/lake.jpg", "a lake");
    let (mut app, docd) = chooser(&home, asks(How::One, pictures()));
    app.double_click(Role::GridCell, "2025");
    app.settle();
    app.double_click(Role::GridCell, "lake.jpg");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("pictures/2025/lake.jpg")]);
    assert_eq!(app.windows(), 0);
}

#[test]
fn every_file_shows_where_the_person_wants_that_and_several_are_chosen() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::Many, pictures()));
    app.click(Role::ComboBox, "Show");
    app.click(Role::ListItem, "All files");
    app.settle();
    app.click(Role::GridCell, "fog.png");
    app.click_with(Role::GridCell, "list.txt", Modifiers::CTRL);
    app.settle();
    app.find_containing(Role::Label, "gets these 2 files and nothing else.");
    app.click(Role::Button, "Choose");
    app.settle();
    assert_eq!(chosen(&docd), ["pictures/fog.png", "pictures/list.txt"].map(|at| home.path(at)));
}

#[test]
fn what_goes_along_is_said() {
    let home = home();
    let along = Along { path: home.path("pictures/duke.srt"), folder: false };
    let (mut app, _docd) = chooser_with(&home, asks(How::One, pictures()), vec![along]);
    app.click(Role::GridCell, "duke.JPG");
    app.settle();
    let words = "gets this file, and “duke.srt”, which belongs to it.";
    app.find_containing(Role::Label, words);
}

#[test]
fn a_file_that_has_the_name_is_asked_about_in_the_same_window() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::Save("notes.txt".into()), texts()));
    app.expect(Role::Heading, "Save as");
    assert_eq!(app.find(Role::TextField, "Name").value(), "notes.txt");
    app.check_accessibility();
    app.press("enter");
    app.settle();
    app.find_containing(Role::Label, "Replace notes.txt? It is from");
    app.click(Role::Button, "Another name");
    app.expect(Role::Button, "Save");

    app.click(Role::Button, "Save");
    app.settle();
    app.click(Role::Button, "Keep both");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("documents/notes (2).txt")]);
    assert_eq!(app.windows(), 0);
}

#[test]
fn a_file_is_replaced_once_the_person_said_so() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::Save("list".into()), texts()));
    app.click(Role::Row, "notes.txt");
    app.settle();
    assert_eq!(app.find(Role::TextField, "Name").value(), "notes.txt");
    app.click(Role::Button, "Save");
    app.settle();
    app.click(Role::Button, "Replace");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("documents/notes.txt")]);
}

#[test]
fn the_name_is_typed_over_and_keeps_the_ending_of_its_kind() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::Save("draft.txt".into()), texts()));
    // The name is marked without its ending.
    app.type_text("letter");
    app.settle();
    assert_eq!(app.find(Role::TextField, "Name").value(), "letter.txt");
    app.click(Role::ComboBox, "Kind");
    app.click(Role::ListItem, "Markdown (.md)");
    app.settle();
    assert_eq!(app.find(Role::TextField, "Name").value(), "letter.md");
    app.click(Role::Button, "Save");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("documents/letter.md")]);
}

#[test]
fn a_name_that_begins_like_a_path_is_one() {
    let home = home();
    let (mut app, _docd) = chooser(&home, asks(How::Save(String::new()), Vec::new()));
    app.type_text("/system");
    app.settle();
    assert_eq!(app.find(Role::TextField, "Name").value(), "");
    assert_eq!(app.focused().expect("the address has the keyboard").value(), "/system");
}

#[test]
fn a_folder_is_chosen_by_being_in_it() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::Folder, Vec::new()));
    app.expect_none(Role::Row, "notes.txt");
    app.double_click(Role::Row, "taxes");
    app.settle();
    app.find_containing(Role::Label, "will be able to change everything inside “taxes”.");
    app.click(Role::Button, "Choose this folder");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("documents/taxes")]);
}

#[test]
fn escape_chooses_nothing() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::One, pictures()));
    app.click(Role::GridCell, "duke.JPG");
    app.press("escape");
    app.settle();
    assert_eq!(app.windows(), 0);
    while let Some(ask) = docd.asked_yet() {
        assert!(!matches!(ask, Ask::Manage(Manage::Chosen { .. })), "{ask:?}");
    }
}

#[test]
fn a_chooser_has_one_tab_and_no_trash() {
    let home = home();
    let (mut app, _docd) = chooser(&home, asks(How::One, pictures()));
    app.expect_none(Role::TreeItem, "Trash");
    app.press("ctrl+t");
    app.press("ctrl+n");
    app.settle();
    app.expect(Role::Heading, "Choose a file");
    assert_eq!(app.windows(), 1);
}
