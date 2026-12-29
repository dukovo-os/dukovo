// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop starts because docd says so.

use file_kit::menus::Does;
use file_kit::work::Starts;
use file_work::apps::{Opens, Start, With};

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
    starts(&mut stage, Starts::App(start, None));
    let launches = |ask: &ShellRequest| matches!(ask, ShellRequest::Launch { .. });
    assert!(!stage.asked().iter().any(launches), "the window server starts no app with files");
    stage.app.settle();
    stage.app.window(2);
    stage.app.find_containing(Role::Label, "Meander could not be started");
}

/// What was asked of the window server to be launched since the last call:
/// the app, its page and how it opens.
fn launched(stage: &mut Stage) -> Vec<(String, Option<String>, How)> {
    let asked = stage.asked().into_iter();
    let launches = asked.filter_map(|ask| match ask {
        ShellRequest::Launch { launcher, task, how, .. } => Some((launcher, task, how)),
        _ => None,
    });
    launches.collect()
}

#[test]
fn the_window_server_starts_atlas_for_what_a_line_of_a_menu_does() {
    let paths = ["/users/dana/50 %.txt".to_owned()];
    let preview = Start {
        with: With::of(file_kit::opening::PREVIEW),
        name: "Preview".into(),
        terminal: false,
        files: paths.to_vec(),
    };
    let opened = WorkCommand::Opened(Ok(Opens { starts: vec![preview], left: Vec::new() }));
    let properties = WorkCommand::atlas(&Does::Properties, &paths).unwrap();
    for (command, does) in [(properties, Does::Properties), (opened, Does::Preview)] {
        let mut stage = Stage::new(&[]);
        stage.asked();
        stage.app.run(DeskCommand::Work(command));
        let launched = launched(&mut stage);
        let [(app, Some(page), How::Person)] = &launched[..] else { panic!("{launched:?}") };
        assert_eq!(app, "atlas");
        // The page is one of the image's launcher, and leads to the link.
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
        let atlas = launchers::system_launcher(&folder, "atlas").unwrap();
        assert_eq!(atlas.command(Some(page)).unwrap()[1..], [format!("atlas://{page}")]);
        let number = page.strip_prefix("asked/").unwrap();
        let link = fs::read_to_string(stage.home.join(".run/atlas-asked").join(number)).unwrap();
        assert_eq!(file_kit::asked::of_link(&link), Some((does, paths.to_vec())));
    }
}

#[test]
fn an_app_opens_files_with_another_only_while_the_person_works_in_it() {
    let start = || Start {
        with: With::of("gone"),
        name: "Meander".into(),
        terminal: false,
        files: vec!["/documents/3/plan.txt".into()],
    };
    let by = || Some("org.draw".to_owned());
    let active = |app: &str| with(window(1, app), state::ACTIVE);
    let mut stage = Stage::new(&[]);
    let shown = stage.open();
    for windows in [
        vec![],
        vec![window(1, "org.draw/main"), with(window(2, "terminal"), 0)],
        vec![active("org.drawer/main"), window(2, "org.draw/main")],
    ] {
        stage.windows(windows);
        starts(&mut stage, Starts::App(start(), by()));
        assert_eq!(stage.open(), shown, "no app is started, and nothing said of one");
    }
    stage.windows(vec![active("org.draw/main")]);
    starts(&mut stage, Starts::App(start(), by()));
    assert_eq!(stage.open(), shown + 1);
    stage.app.window(2);
    stage.app.find_containing(Role::Label, "Meander could not be started");
}
