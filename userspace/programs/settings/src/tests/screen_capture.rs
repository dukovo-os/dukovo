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
