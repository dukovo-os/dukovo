// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page Search, with a findd that the test plays.

use file_kit::index::{Does, Status, Waits};
use finding::ask::{Answer, Ask};
use finding::testing::{done, findd};

use super::*;

/// An index of which half is read.
fn half() -> Status {
    Status {
        does: Does::Inside,
        names: 48_210,
        read: 12_400,
        unread: 17_700,
        bytes: 214_000_000,
        ..Status::default()
    }
}

/// The window on the page, with `files` as the person's files.json, in which
/// `HOME` is their home, and a findd that says `status`. Gives what it was asked besides.
fn on_search(files: &str, status: Status) -> (Stage, Arc<Mutex<Vec<Ask>>>) {
    let folder = Folder::with("", "");
    let files_of = folder.files();
    if !files.is_empty() {
        let home = folder.path().to_str().unwrap();
        fs::write(&files_of.files.1, files.replace("HOME", home)).unwrap();
    }
    fs::create_dir_all(files_of.computer.findd.parent().unwrap()).unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let hears = Arc::clone(&asked);
    findd(&files_of.computer.findd, move |ask| {
        if *ask == Ask::Status {
            return vec![(0, Answer::Status(Box::new(status.clone())))];
        }
        hears.lock().unwrap().push(ask.clone());
        vec![done(0)]
    });
    let mut stage = Stage::opened(folder);
    stage.go("Search");
    (stage, asked)
}

impl Stage {
    /// What the page says of how far it is.
    fn how_far(&mut self) -> String {
        self.app.find_id("search.how-far").text()
    }

    /// Settles until findd said how far it is.
    fn until_known(&mut self) {
        self.until(|app| app.find_id("search.how-far").text().contains("Names"));
    }
}

#[test]
fn search_shows_how_far_it_is_and_which_folders_are_in_it() {
    let files = r#"{"search": {"add": ["/shared/family"], "skip": ["HOME/diary"]}}"#;
    let (mut stage, _) = on_search(files, half());
    stage.until_known();
    stage.app.snapshot("search");
    stage.app.check_accessibility();

    let said = stage.how_far();
    let names = "Names: all 48,210 files";
    let inside = "Inside files: 12,400 of 30,100";
    let rest = "It goes on when you are not busy. Nothing leaves this computer.";
    for words in [names, inside, rest] {
        assert!(said.contains(words), "{words}: {said}");
    }
    for words in ["family, in Shared", "diary", "Build folders in Development"] {
        stage.app.expect(Role::Label, words);
    }
    stage.app.expect(Role::Label, "It takes 214 MB on Main disk.");
}

#[test]
fn a_folder_goes_out_of_a_list_at_once_and_build_folders_come_in() {
    let (mut stage, _) = on_search(r#"{"search": {"add": ["/shared/family"]}}"#, half());
    stage.until_known();
    stage.app.click(Role::Link, "Remove");
    stage.until(|app| !app.has(Role::Label, "family, in Shared"));
    assert_eq!(stage.folder.has(Key::Files("search.add")), Some(json!([])));
    stage.app.click(Role::Link, "Add");
    stage.until(|app| app.has(Role::Link, "Remove"));
    assert_eq!(stage.folder.has(Key::Files("search.built")), Some(json!(true)));
    stage.app.click(Role::Link, "Remove");
    stage.until(|app| app.has(Role::Link, "Add"));
    assert_eq!(stage.folder.has(Key::Files("search.built")), Some(json!(false)));
}

#[test]
fn the_index_is_built_again_when_the_person_says_so() {
    let (mut stage, asked) = on_search("", half());
    stage.until_known();
    stage.app.click(Role::Button, "Build it again");
    stage.until(|_| !asked.lock().unwrap().is_empty());
    assert_eq!(*asked.lock().unwrap(), [Ask::Again { folder: None }]);
}

#[test]
fn the_page_says_why_nothing_goes_on() {
    let waits = Status { does: Does::Waits(Waits::Battery), unwatched: 2, ..half() };
    let (mut stage, _) = on_search("", waits);
    stage.until_known();
    let said = stage.how_far();
    assert!(said.contains("It goes on when the computer is plugged in. Nothing"), "{said}");
    assert!(said.contains("2 folders more than can be watched"), "{said}");
}

#[test]
fn with_files_off_the_rest_waits() {
    let (mut stage, _) = on_search(r#"{"search": {"files": false}}"#, Status::default());
    assert_eq!(stage.how_far(), "Files are not in search now");
    let inside = stage.app.find(Role::CheckBox, "Look at what is inside files");
    assert!(!inside.is_enabled());
    let again = stage.app.find(Role::Button, "Build it again");
    assert!(!again.is_enabled());
}

#[test]
fn searches_that_are_not_to_be_kept_are_forgotten_without_atlas() {
    let (mut stage, _) = on_search(r#"{"search": {"remember": true}}"#, half());
    stage.until_known();
    let places = file_kit::places::Places::new(stage.folder.path().to_str().unwrap());
    let mut lately = file_kit::lately::Lately::read(&places);
    lately.looked_for("diary").unwrap().write().unwrap();
    stage.app.click(Role::CheckBox, "Remember my searches");
    stage.until(|_| file_kit::lately::Lately::read(&places).searches().next().is_none());
}
