// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop starts because docd says so.

use file_kit::work::Starts;
use file_work::apps::{Start, With};

use super::*;
use crate::desk::WorkCommand;

fn starts(stage: &mut Stage, what: Starts) {
    stage.asked();
    stage.app.run_unasked(DeskCommand::Work(WorkCommand::Starts(what)));
}

#[test]
fn the_chooser_is_opened_by_its_number_as_a_page_of_atlas() {
    let mut stage = Stage::new(&[]);
    starts(&mut stage, Starts::Chooser(12));
    let asked = stage.asked();
    let [ShellRequest::Launch { launcher, task, folder, how, .. }] = &asked[..] else {
        panic!("{asked:?}")
    };
    assert_eq!((launcher.as_str(), task.as_deref()), ("atlas", Some("choose/12")));
    assert_eq!((folder, *how), (&None, How::Quiet));
    // The file that makes it a link of Atlas's is the image's.
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
    let atlas = launchers::system_launcher(&folder, "atlas").unwrap();
    assert_eq!(atlas.command(task.as_deref()).unwrap()[1..], ["atlas://choose/12"]);
}

#[test]
fn an_app_that_cannot_be_started_with_a_file_says_why() {
    let mut stage = Stage::new(&[]);
    let start = Start {
        with: With::of("gone"),
        name: "Meander".into(),
        terminal: false,
        files: vec!["/documents/3/plan.txt".into()],
    };
    starts(&mut stage, Starts::App(start));
    let launches = |ask: &ShellRequest| matches!(ask, ShellRequest::Launch { .. });
    assert!(!stage.asked().iter().any(launches), "the window server starts no app with files");
    stage.app.settle();
    stage.app.window(2);
    stage.app.find_containing(Role::Label, "Meander could not be started");
}

#[test]
fn a_file_is_shown_in_its_folder_by_atlas() {
    let mut stage = Stage::new(&[]);
    starts(&mut stage, Starts::Show { path: "/users/dana/lake.jpg".into(), app: None });
    stage.app.settle();
    // There is no Atlas where the tests run.
    stage.app.window(2);
    stage.app.find_containing(Role::Label, "Atlas could not be started");
}

#[test]
fn an_app_that_the_person_is_not_in_shows_no_file() {
    let shown = |windows: Vec<ShellWindow>| {
        let mut stage = Stage::new(&[]);
        stage.windows(windows);
        let (path, app) = ("/users/dana/lake.jpg".into(), Some("org.draw".into()));
        let before = stage.app.windows();
        starts(&mut stage, Starts::Show { path, app });
        stage.app.settle();
        // There is no Atlas where the tests run, which a window tells.
        stage.app.windows() > before
    };
    let at_work = |app: &str| with(window(2, app), state::ACTIVE);
    assert!(shown(vec![at_work("org.draw/main")]));
    assert!(!shown(vec![window(1, "org.draw/main"), at_work("org.play/main")]));
    assert!(!shown(vec![window(1, "org.draw/main")]));
    // A window's own word for its app is not another's.
    let claims = ShellWindow { program: "org.draw".into(), ..at_work("org.play/main") };
    assert!(!shown(vec![claims]));
}
