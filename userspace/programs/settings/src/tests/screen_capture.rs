// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page Screen capture.

use super::*;

fn on_page() -> Stage {
    let mut stage = Stage::new();
    stage.go("Screen capture");
    stage
}

fn has(stage: &Stage, key: &'static str) -> Option<Value> {
    stage.folder.has(Key::Windows(key))
}

#[test]
fn screen_capture_as_it_is_drawn() {
    let mut stage = on_page();
    stage.app.expect(Role::Label, "~/pictures/screenshots");
    stage.app.check_accessibility();
    stage.app.snapshot("screen-capture");
}

#[test]
fn pictures_go_to_the_folder_that_is_chosen() {
    let mut stage = on_page();
    stage.app.click(Role::Button, "Choose...");
    stage.app.cancel_file_chooser();
    stage.app.settle();
    assert_eq!(has(&stage, "picture_folder"), None);
    let home = stage.folder.files().home;
    for (chosen, kept) in
        [(home.join("shots"), "~/shots"), ("/drives/stick".into(), "/drives/stick")]
    {
        stage.app.click(Role::Button, "Choose...");
        stage.app.answer_file_chooser([chosen]);
        stage.app.settle();
        assert_eq!(has(&stage, "picture_folder"), Some(json!(kept)));
        stage.app.expect(Role::Label, kept);
    }
}

#[test]
fn how_the_bar_begins_and_what_is_in_a_picture_are_chosen() {
    let mut stage = on_page();
    stage.app.click(Role::RadioButton, "What I took last");
    let switches = [
        ("The frame stays until I press Enter", "picture_stays"),
        ("Its shadow is in the picture", "picture_shadow"),
        ("It is in the picture", "picture_pointer"),
    ];
    for (words, key) in switches {
        assert_eq!(has(&stage, key), None);
        stage.app.click(Role::Switch, words);
        stage.app.settle();
        assert_eq!(has(&stage, key), Some(json!(true)), "{words}");
    }
    assert_eq!(has(&stage, "picture_as_last"), Some(json!(true)));
}

#[test]
fn a_folder_that_is_fixed_is_not_chosen_and_says_why() {
    let system = r#"{"fixed": ["picture_folder"], "picture_folder": "/pictures"}"#;
    let folder = Folder::with("", "");
    fs::write(folder.files().system(crate::key::File::Windows), system).unwrap();
    let mut stage = Stage::opened(folder);
    stage.go("Screen capture");
    stage.app.expect(Role::Label, "/pictures");
    assert!(!stage.app.find(Role::Button, "Choose...").is_enabled());
}

#[test]
fn a_folder_that_is_gone_is_said_to_be_gone_and_one_at_home_is_made_later() {
    let gone = "This folder is not there now. If it is on a drive, plug that in before you take a \
                picture.";
    for (folder, is_gone) in
        [("/volumes/stick/shots", true), ("/tmp", false), ("~/not/made/yet", false)]
    {
        let files = Folder::with("", "");
        let set = json!({ "picture_folder": folder }).to_string();
        fs::write(files.files().windows.1, set).unwrap();
        let mut stage = Stage::opened(files);
        stage.go("Screen capture");
        stage.app.settle();
        stage.app.expect(Role::Label, folder);
        assert_eq!(stage.app.has(Role::Label, gone), is_gone, "{folder}");
        let choose = stage.app.find(Role::Button, "Choose...");
        assert_eq!(choose.description(), folder, "who hears the page hears it with the button");
        if is_gone {
            stage.app.check_accessibility();
            stage.app.snapshot_in("screen-capture-gone", FURTHER);
        }
    }
}
