// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The chooser, played against a docd that has one program waiting for it.

use std::time::{Duration, Instant};

use dukui::FileRef;
use dukui::access::Role;
use dukui::clipboard::ClipboardData;
use dukui::drag::DropOperation;
use dukui::prelude::*;
use dukui::testing::{Direction, Modifiers, TestApp, Variants};
use file_kit::search::Finder;
use file_work::apps::{
    Along, Answer, Choose, Choosing, How, Kind, Manage, NotInPlace, Recent, Refused,
};
use file_work::ask::{self, Ask};
use file_work::plan::{Act, Moment, Seen};
use file_work::said::{self, Group};
use file_work::split;
use finding::ask::{Answer as Finds, Ask as Asks};
use finding::class::Class;
use finding::order::Why;
use finding::testing::{done, findd, row};

use super::of_number;
use crate::kept::Kept;
use crate::pictured::Pictured;
use crate::scratch::Scratch;
use file_work::testing::{Played, done as is_done};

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

/// What docd says of a program that would work in the folder at `folder`.
fn may(folder: &str) -> Answer {
    let why = match split(folder) {
        Some((_, "keys")) => NotInPlace::Keys,
        Some((_, "link")) => NotInPlace::Link,
        _ => return Answer::Ok,
    };
    Answer::Refused(Refused::InPlace(why))
}

/// The chooser that `asked` is for, and the docd behind it.
fn chooser(home: &Scratch, asked: Choosing) -> (TestApp, Played) {
    chooser_with(home, asked, Vec::new())
}

/// The same where `along` goes along with what is chosen.
fn chooser_with(home: &Scratch, asked: Choosing, along: Vec<Along>) -> (TestApp, Played) {
    chooser_where(home, asked, along, |_| Answer::Ok)
}

/// The same where docd answers a choice of `files` as `takes` says. A
/// picture, a text and a folder were opened lately, in this order, and any
/// word finds them.
fn chooser_where(
    home: &Scratch,
    asked: Choosing,
    along: Vec<Along>,
    mut takes: impl FnMut(&[String]) -> Answer + Send + 'static,
) -> (TestApp, Played) {
    let lately = [("pictures/fog.png", 3), ("documents/notes.txt", 2), ("documents/taxes", 1)];
    let recent = lately.map(|(name, at)| {
        let at = Moment(1_577_361_600 + at, 0);
        Recent { path: home.path(name), at, times: 1, app: None }
    });
    let folders = ["pictures", "documents"].map(|name| home.path(name));
    findd(home.path(".find"), move |ask| match ask {
        Asks::Find(_) => {
            let rows = vec![
                row(&folders[0], "fog.png", Why::Begins),
                row(&folders[1], "notes.txt", Why::Begins),
                finding::ask::Row {
                    class: Class::Folder,
                    ..row(&folders[1], "taxes", Why::Begins)
                },
            ];
            vec![(0, Finds::Found(rows)), done(3)]
        }
        _ => Vec::new(),
    });
    let docd = Played::new(home, move |ask| match ask {
        Ask::Manage(Manage::Recents) => vec![ask::Answer::App(Answer::Recents)],
        Ask::Manage(Manage::Recent { .. }) => {
            let rows = Group { rows: recent.to_vec(), more: false };
            vec![ask::Answer::App(Answer::Recent(rows))]
        }
        Ask::Manage(Manage::Choosing { chooser: NUMBER }) => {
            vec![ask::Answer::App(Answer::Choosing(Box::new(asked.clone())))]
        }
        Ask::Manage(Manage::Along { .. }) => {
            vec![ask::Answer::App(Answer::Along(along.clone()))]
        }
        Ask::Manage(Manage::MayChoose { folder, .. }) => vec![ask::Answer::App(may(folder))],
        Ask::Manage(Manage::Chosen { files, .. }) => vec![ask::Answer::App(takes(files))],
        Ask::Do(_) => vec![is_done(None, Vec::new())],
        _ => Vec::new(),
    });
    let finder = Finder::at(home.path(".find"), home.path(""));
    let common = home.common().finding_with(finder);
    let common = common.served_by(file_kit::work::Docd::new(&docd.socket));
    let app = App::new("org.dukovo.atlas.test")
        .model_with(move || common)
        .model_with(|| Pictured::new(Shared::of_app()))
        .model_with(Kept::default)
        .window(|| of_number(NUMBER).expect("docd has no such chooser"));
    let mut app = TestApp::new(app);
    app.settle();
    // What was pressed in the program's window as this one came does nothing.
    app.advance(Duration::from_millis(500));
    (app, docd)
}

/// What the program gets.
fn chosen(docd: &Played) -> Vec<String> {
    chosen_over(docd).0
}

/// The same, with the file that it is to replace.
fn chosen_over(docd: &Played) -> (Vec<String>, Option<Seen>) {
    loop {
        if let Ask::Manage(Manage::Chosen { chooser: NUMBER, files, over }) = docd.asked() {
            return (files, over);
        }
    }
}

/// Fails if the program got anything.
fn got_nothing(docd: &Played) {
    while let Some(ask) = docd.asked_yet() {
        assert!(!matches!(ask, Ask::Manage(Manage::Chosen { .. })), "{ask:?}");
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
    let notes = home.path("documents/notes.txt");
    let seen = Seen::from(&std::fs::metadata(&notes).unwrap());
    assert_eq!(chosen_over(&docd), (vec![notes], Some(seen)));
}

#[test]
fn enter_pressed_twice_replaces_nothing() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::Save("notes.txt".into()), texts()));
    app.press("enter");
    app.settle();
    app.expect(Role::Button, "Replace");
    app.press("enter");
    app.settle();
    app.expect(Role::Button, "Save");
    got_nothing(&docd);
}

#[test]
fn a_file_that_came_while_the_person_looked_is_asked_about() {
    let home = home();
    let letter = home.path("documents/letter.txt");
    let its = letter.clone();
    // Another program is a moment sooner.
    let (mut app, docd) = chooser_where(
        &home,
        asks(How::Save("letter.txt".into()), texts()),
        Vec::new(),
        move |_| {
            if std::fs::exists(&its).unwrap() {
                return Answer::Ok;
            }
            std::fs::write(&its, "Dear").unwrap();
            Answer::Refused(Refused::Failed(said::Why::Taken))
        },
    );
    app.click(Role::Button, "Save");
    app.settle();
    assert_eq!(chosen_over(&docd), (vec![letter.clone()], None));
    app.find_containing(Role::Label, "Replace letter.txt? It is from");
    app.click(Role::Button, "Replace");
    app.settle();
    let seen = Seen::from(&std::fs::metadata(&letter).unwrap());
    assert_eq!(chosen_over(&docd), (vec![letter], Some(seen)));
    assert_eq!(app.windows(), 0);
}

#[test]
fn the_question_goes_with_the_folder_it_is_about() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::Save("notes.txt".into()), texts()));
    app.click(Role::Button, "Save");
    app.settle();
    app.expect(Role::Button, "Replace");
    app.double_click(Role::Row, "taxes");
    app.settle();
    app.expect_none(Role::Button, "Replace");
    app.click(Role::Button, "Save");
    app.settle();
    assert_eq!(chosen_over(&docd), (vec![home.path("documents/taxes/notes.txt")], None));
}

#[test]
fn a_file_dropped_from_another_program_is_shown_where_it_is_and_stays_there() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::One, texts()));
    home.write("pictures/2025/tale.txt", "Once");
    let tale = ClipboardData::files([FileRef::at(home.path("pictures/2025/tale.txt"))]);
    let to = (Role::Row, "taxes");
    let done = app.drag_from_another_app(&tale, to, Modifiers::NONE);
    assert_eq!(done, Some(DropOperation::Copy));
    app.settle();
    assert!(app.find(Role::Row, "tale.txt").is_selected());
    app.click(Role::Button, "Choose");
    app.settle();
    let work = |ask: &Ask| matches!(ask, Ask::Do(_));
    loop {
        let ask = docd.asked();
        assert!(!work(&ask), "{ask:?}");
        if let Ask::Manage(Manage::Chosen { files, .. }) = ask {
            assert_eq!(files, [home.path("pictures/2025/tale.txt")]);
            break;
        }
    }
}

#[test]
fn a_file_that_is_dragged_in_the_chooser_goes_where_it_is_dropped() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::One, texts()));
    // A press on a row that is not chosen draws a frame.
    app.click(Role::Row, "notes.txt");
    app.advance(Duration::from_secs(1));
    app.drag((Role::Row, "notes.txt"), (Role::Row, "taxes"));
    let work = loop {
        if let Ask::Do(work) = docd.asked() {
            break work;
        }
    };
    assert_eq!(work.act, Act::Move);
    let to = work.items.items[0].to.clone();
    assert_eq!(to, Some(home.path("documents/taxes/notes.txt")));
}

#[test]
fn a_kind_gives_no_ending_to_a_name_that_is_not_there() {
    let home = home();
    let (mut app, _docd) = chooser(&home, asks(How::Save(String::new()), texts()));
    app.click(Role::ComboBox, "Kind");
    app.click(Role::ListItem, "Markdown (.md)");
    app.settle();
    assert_eq!(app.find(Role::TextField, "Name").value(), "");
}

#[test]
fn a_folder_that_is_gone_since_the_last_time_is_not_begun_in() {
    let home = home();
    let folder = Some(home.path("documents/gone"));
    let (mut app, _docd) = chooser(&home, Choosing { folder, ..asks(How::One, texts()) });
    app.expect(Role::Row, "notes.txt");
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
fn a_folder_to_read_is_chosen_the_same_way_and_the_window_says_what_is_given() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::FolderToRead, Vec::new()));
    app.expect_none(Role::Row, "notes.txt");
    app.double_click(Role::Row, "taxes");
    app.settle();
    app.find_containing(Role::Label, "read everything inside “taxes”, and change nothing.");
    app.click(Role::Button, "Choose this folder");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("documents/taxes")]);
}

const RUNS_LATER: &str = "What it changes there can run on your computer later: when you build or \
                          start something in this folder, or use Git there.";
const MEANS: &str = "What your choice means";
const KEEPS: &str = "It keeps this folder until you take it back in Settings.";

/// What such a folder means is said in the system's own words.
#[test]
fn before_a_program_works_in_a_folder_the_person_reads_what_that_means() {
    let home = home();
    let mut asked = asks(How::FolderInPlace, Vec::new());
    asked.choose.title = Some("Choose a picture".into());
    let (mut app, docd) = chooser(&home, asked);
    app.find(Role::Dialog, "Choose a folder");
    assert!(!app.has(Role::Dialog, "Choose a picture"), "not in the program's words");
    app.double_click(Role::Row, "taxes");
    app.settle();
    app.find_containing(Role::Label, "will be able to change everything inside “taxes”.");
    app.find(Role::Label, RUNS_LATER);
    app.find(Role::Label, KEEPS);
    app.check_accessibility();
    app.find(Role::Group, MEANS).snapshot("chooser-in-place");
    app.resize(420, 480);
    app.settle();
    let looks = Variants::DEFAULT
        .union(Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 100, Direction::RightToLeft));
    app.find(Role::Group, MEANS).snapshot_in("chooser-in-place-narrow", looks);
    app.click(Role::Button, "Choose this folder");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("documents/taxes")]);
}

/// The boot test `atlas-in-place` chooses with the same keys.
#[test]
fn a_folder_to_work_in_is_chosen_by_the_keyboard_alone() {
    let home = home();
    home.folder("documents/taxes/plans");
    let (mut app, docd) = chooser(&home, asks(How::FolderInPlace, Vec::new()));
    app.press("ctrl+l");
    app.type_text(&home.path("documents/taxes"));
    app.press("enter");
    app.settle();
    // Past the line between the places and the folder.
    app.press("tab");
    app.press("tab");
    assert_eq!(app.focused().expect("the button").text(), "Choose this folder");
    app.press("enter");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("documents/taxes")]);
}

#[test]
fn an_empty_folder_to_work_in_is_chosen_by_the_keyboard_alone() {
    let home = home();
    home.write("documents/taxes/2025.txt", "Paid");
    let (mut app, docd) = chooser(&home, asks(How::FolderInPlace, Vec::new()));
    app.press("ctrl+l");
    app.type_text(&home.path("documents/taxes"));
    app.press("enter");
    app.settle();
    app.find(Role::Heading, "No folders here");
    // "New folder", the line between the places and the folder, the button.
    for _ in 0..3 {
        app.press("tab");
    }
    assert_eq!(app.focused().expect("the button").text(), "Choose this folder");
    app.press("enter");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("documents/taxes")]);
}

/// Why the folder can't be chosen stands over the button, so no tip says it
/// again over that line, and one Escape goes to the window.
#[test]
fn escape_closes_the_window_while_the_pointer_is_on_the_button_that_is_off() {
    let home = home();
    home.folder("documents/keys");
    let (mut app, docd) = chooser(&home, asks(How::FolderInPlace, Vec::new()));
    app.click(Role::Row, "keys");
    app.settle();
    app.hover(Role::Button, "Choose this folder");
    app.advance(Duration::from_secs(1));
    app.press("escape");
    app.settle();
    got_nothing(&docd);
    assert_eq!(app.windows(), 0);
}

/// The button is off, and one line says why.
#[test]
fn a_folder_that_no_program_works_in_cannot_be_chosen_for_it() {
    let home = home();
    home.folder("documents/keys");
    home.folder("documents/taxes/plans");
    std::os::unix::fs::symlink(home.path("documents/taxes/plans"), home.path("documents/link"))
        .expect("a link");
    let (mut app, docd) = chooser(&home, asks(How::FolderInPlace, Vec::new()));
    for (name, why) in [
        (
            "keys",
            "This folder holds keys, or files that programs start from. Choose another, or one in it \
             that has none.",
        ),
        ("link", "This is a link. Choose the folder it leads to."),
    ] {
        app.click(Role::Row, name);
        app.settle();
        app.find(Role::Label, why);
        assert!(!app.has(Role::Label, RUNS_LATER), "one line alone");
        assert!(!app.find(Role::Button, "Choose this folder").is_enabled(), "{name}");
        if name == "keys" {
            app.find(Role::Group, MEANS).snapshot("chooser-in-place-kept");
        }
    }
    got_nothing(&docd);
    app.click(Role::Row, "taxes");
    app.settle();
    app.find(Role::Label, KEEPS);
    assert!(app.find(Role::Button, "Choose this folder").is_enabled());
}

#[test]
fn what_is_found_as_the_folder_is_looked_through_is_said_and_another_can_be_chosen() {
    let home = home();
    home.folder("documents/plans");
    let (goes, waits) = std::sync::mpsc::channel::<()>();
    let (mut app, docd) =
        chooser_where(&home, asks(How::FolderInPlace, Vec::new()), Vec::new(), move |files| {
            if files[0].ends_with("plans") {
                return Answer::Ok;
            }
            waits.recv().expect("the test ended");
            Answer::Refused(Refused::InPlace(NotInPlace::OtherName))
        });
    app.click(Role::Row, "taxes");
    app.settle();
    app.click(Role::Button, "Choose this folder");
    app.find(Role::Label, "Looking through the folder…");
    assert!(!app.find(Role::Button, "Choose this folder").is_enabled());
    assert!(app.find(Role::Button, "Cancel").is_enabled());
    goes.send(()).expect("docd waits");
    until(&mut app, Role::Label, OTHER_NAME);
    assert_eq!(chosen(&docd), [home.path("documents/taxes")]);
    app.click(Role::Row, "plans");
    app.settle();
    assert!(!app.has(Role::Label, OTHER_NAME));
    app.click(Role::Button, "Choose this folder");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("documents/plans")]);
}

const OTHER_NAME: &str = "A file in this folder is also one of your keys or settings, under a \
                          second name. Choose another folder.";

/// Runs `app` until something with `role` is called `name`.
fn until(app: &mut TestApp, role: Role, name: &str) {
    let begun = Instant::now();
    while !app.has(role, name) {
        assert!(begun.elapsed() < Duration::from_secs(10), "{name:?} does not come");
        std::thread::sleep(Duration::from_millis(5));
        app.settle();
    }
}

#[test]
fn a_picture_is_found_by_its_name_and_other_files_stay_away() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::One, pictures()));
    app.press("ctrl+f");
    app.type_text("fo");
    until(&mut app, Role::GridCell, "fog.png");
    app.expect_none(Role::GridCell, "notes.txt");
    app.check_accessibility();
    app.press("enter");
    app.settle();
    app.press("enter");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("pictures/fog.png")]);
}

#[test]
fn a_folder_that_was_found_is_opened_on_the_way_to_a_file() {
    let home = home();
    home.write("documents/taxes/2025.txt", "Paid");
    let (mut app, docd) = chooser(&home, asks(How::One, texts()));
    app.press("ctrl+f");
    app.type_text("tax");
    until(&mut app, Role::ListItem, "taxes");
    app.click(Role::ListItem, "taxes");
    app.settle();
    app.click(Role::Button, "Choose");
    until(&mut app, Role::Row, "2025.txt");
    got_nothing(&docd);
}

#[test]
fn a_folder_that_was_found_is_the_choice() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::Folder, Vec::new()));
    app.press("ctrl+f");
    app.type_text("tax");
    until(&mut app, Role::ListItem, "taxes");
    app.expect_none(Role::ListItem, "notes.txt");
    assert!(!app.find(Role::Button, "Choose this folder").is_enabled());
    app.click(Role::ListItem, "taxes");
    app.settle();
    app.click(Role::Button, "Choose this folder");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("documents/taxes")]);
}

#[test]
fn the_recent_files_have_an_order_of_their_own_which_no_folder_takes() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::Many, texts()));
    app.click(Role::ComboBox, "Show");
    app.click(Role::ListItem, "All files");
    app.settle();
    app.click(Role::TreeItem, "Recent");
    until(&mut app, Role::Row, "fog.png");
    app.expect(Role::ColumnHeader, "Opened");
    app.check_accessibility();
    app.press("alt+left");
    until(&mut app, Role::Row, "readme.md");
    app.expect_none(Role::ColumnHeader, "Opened");
    app.press("alt+right");
    until(&mut app, Role::Row, "fog.png");
    app.double_click(Role::Row, "fog.png");
    app.settle();
    assert_eq!(chosen(&docd), [home.path("pictures/fog.png")]);
}

#[test]
fn the_preview_shows_beside_the_files_for_this_choice_alone() {
    let home = home();
    let (mut app, _docd) = chooser(&home, asks(How::One, pictures()));
    app.expect_none(Role::Group, "Preview");
    app.click(Role::ToggleButton, "Preview pane");
    app.click(Role::GridCell, "coast.jpg");
    app.settle();
    app.find(Role::Group, "Preview").find_containing(Role::Label, "coast.jpg");
    app.check_accessibility();
    app.press("f7");
    app.settle();
    app.expect_none(Role::Group, "Preview");
}

#[test]
fn escape_chooses_nothing() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::One, pictures()));
    app.click(Role::GridCell, "duke.JPG");
    app.press("escape");
    app.settle();
    assert_eq!(app.windows(), 0);
    got_nothing(&docd);
}

#[test]
fn a_chooser_that_the_window_server_closes_chooses_nothing() {
    let home = home();
    let (mut app, docd) = chooser(&home, asks(How::Save("notes.txt".into()), texts()));
    app.window(0).close();
    app.settle();
    assert_eq!(app.windows(), 0);
    got_nothing(&docd);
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

#[test]
fn the_button_that_chooses_stands_first_and_cancel_last() {
    let home = home();
    let (mut app, _docd) = chooser(&home, asks(How::One, pictures()));
    let choose = app.find(Role::Button, "Choose").place().unwrap();
    let cancel = app.find(Role::Button, "Cancel").place().unwrap();
    assert!(choose[0] < cancel[0], "{choose:?} {cancel:?}");
}
