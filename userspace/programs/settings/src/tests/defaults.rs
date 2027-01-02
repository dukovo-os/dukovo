// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page Default apps, with a bundled and a docd that the test plays.

use std::collections::BTreeMap;
use std::io::BufReader;
use std::os::unix::net::UnixListener;
use std::sync::{Arc, Mutex};

use file_work::apps::Held;
use file_work::plan::Moment;
use launchers::openers::{self, Opener, Openers, Step};

use super::storage::Docd;
use super::*;

/// What the person chose: the launcher by the kind.
type Choices = Arc<Mutex<BTreeMap<String, String>>>;

/// The launcher of an app for pictures.
const DRAW: &str = "org.example.draw/main";

fn app(launcher: &str, name: &str) -> Opener {
    Opener {
        launcher: launcher.into(),
        key: launcher.contains('/').then(|| "RWQkey".into()),
        name: name.into(),
        change: true,
        terminal: launcher == "nano",
        step: None,
        related: Vec::new(),
    }
}

/// What opens what: the system's preview, nano, which opens text once it is
/// chosen, and two apps for pictures.
fn opened(choices: &BTreeMap<String, String>) -> Vec<Openers> {
    let preview = || app("preview", "Preview");
    let texts = || vec![preview(), app("nano", "nano")];
    let draw = || app(DRAW, "Draw");
    let kinds = [
        ("text/plain", texts()),
        ("text/markdown", texts()),
        ("text/x-shellscript", texts()),
        ("text/html", texts()),
        ("image/png", vec![preview(), draw(), app("org.example.look/main", "Look")]),
        ("image/gif", vec![preview(), draw()]),
        ("application/zip", vec![preview()]),
    ];
    let kinds = kinds.into_iter().map(|(kind, mut apps)| {
        match choices.get(kind).and_then(|its| apps.iter().position(|app| app.launcher == *its)) {
            Some(at) => {
                apps.swap(0, at);
                apps[0].step = Some(Step::Person);
            }
            None => apps[0].step = Some(Step::System),
        }
        Openers { kind: kind.into(), words: String::new(), apps: apps.into() }
    });
    kinds.collect()
}

/// A bundled that keeps what is chosen.
fn bundled(folder: &Folder) -> Choices {
    let choices = Choices::default();
    let its = Arc::clone(&choices);
    let socket = UnixListener::bind(folder.files().bundled).unwrap();
    std::thread::spawn(move || {
        while let Ok((mut stream, _)) = socket.accept() {
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let mut choices = its.lock().unwrap();
            let answer = match line.trim_end().split('\t').collect::<Vec<_>>()[..] {
                ["openers", "desktop"] => openers::write(&opened(&choices)),
                ["choose", "me", launcher, ref kinds @ ..] => {
                    choices.extend(kinds.iter().map(|&kind| (kind.into(), launcher.to_owned())));
                    b"ok\n".to_vec()
                }
                ["unchoose", "me", ref kinds @ ..] => {
                    choices.retain(|kind, _| !kinds.contains(&kind.as_str()));
                    b"ok\n".to_vec()
                }
                _ => b"end\n".to_vec(),
            };
            // A page that is closed waits for no answer.
            let _ = stream.write_all(&answer);
        }
    });
    choices
}

fn held(name: &str) -> Held {
    let place = format!("/users/alex/documents/{name}");
    Held {
        app: "org.example.draw".into(),
        path: place.clone(),
        place,
        folder: false,
        change: true,
        used: Moment(1_800_000_000, 0),
        open: false,
        in_place: false,
    }
}

fn on_page(prepare: impl FnOnce(&Choices, &Docd)) -> (Stage, Choices, Docd) {
    let folder = Folder::with("", "");
    let choices = bundled(&folder);
    let docd = Docd::listen(&folder.files().computer.docd, Vec::new());
    prepare(&choices, &docd);
    let mut stage = Stage::opened(folder);
    stage.go("Default apps");
    stage.app.settle();
    (stage, choices, docd)
}

/// The kinds that something is chosen for.
fn kinds(choices: &Choices) -> Vec<String> {
    choices.lock().unwrap().keys().cloned().collect()
}

#[test]
fn default_apps_as_the_drawing_has_them() {
    let (mut stage, ..) = on_page(|choices, docd| {
        choices.lock().unwrap().insert("text/x-shellscript".into(), "nano".into());
        docd.has().held = vec![held("plan.png"), held("lake.png")];
    });
    stage.app.snapshot("default-apps");
    stage.app.check_accessibility();
}

#[test]
fn an_app_is_chosen_for_all_of_a_task_or_one_kind_and_the_choice_is_taken_back() {
    let (mut stage, choices, _docd) = on_page(|_, _| {});
    stage.app.expect_none(Role::ComboBox, "Music");
    stage.app.click(Role::ComboBox, "Text");
    stage.app.click(Role::ListItem, "nano in Terminal");
    stage.app.settle();
    assert_eq!(kinds(&choices), ["text/markdown", "text/plain", "text/x-shellscript"]);
    stage.app.click(Role::ComboBox, "Markdown document");
    stage.app.click(Role::ListItem, "Use the system's");
    stage.app.settle();
    assert_eq!(kinds(&choices), ["text/plain", "text/x-shellscript"]);
    // The page is put back, and that undone.
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    assert!(kinds(&choices).is_empty());
    stage.app.click(Role::Link, "Undo");
    stage.app.settle();
    assert_eq!(kinds(&choices), ["text/plain", "text/x-shellscript"]);
}

#[test]
fn a_kind_is_found_and_so_are_those_of_an_app() {
    let (mut stage, choices, _docd) = on_page(|choices, _| {
        let drawn = ["image/gif", "image/png"].map(|kind| (kind.into(), DRAW.to_owned()));
        choices.lock().unwrap().extend(drawn);
    });
    // The line of the app stands at the end of the page.
    stage.app.resize(1040, 900);
    stage.app.click(Role::Link, "Change...");
    stage.app.settle();
    stage.app.expect(Role::ComboBox, "GIF picture");
    stage.app.expect_none(Role::ComboBox, "Markdown document");
    stage.app.click(Role::ComboBox, "PNG picture");
    stage.app.click(Role::ListItem, "Look");
    stage.app.settle();
    assert_eq!(choices.lock().unwrap()["image/png"], "org.example.look/main");
    let pictures = stage.app.find(Role::ComboBox, "Pictures").value();
    assert_eq!(pictures, "Several apps");
}

#[test]
fn the_files_of_an_app_are_taken_back_after_a_question() {
    let (mut stage, _choices, docd) = on_page(|_, docd| {
        docd.has().held = vec![held("plan.png"), held("lake.png")];
    });
    // The line of the app stands at the end of the page.
    stage.app.resize(1040, 900);
    stage.app.expect(Role::Label, "Can use plan.png and 1 more file.");
    stage.app.click(Role::Link, "Take back...");
    stage.app.settle();
    stage.app.click(Role::Button, "Leave them");
    stage.app.settle();
    assert_eq!(docd.has().held.len(), 2);
    stage.app.click(Role::Link, "Take back...");
    stage.app.settle();
    stage.app.click(Role::Button, "Take back");
    stage.app.settle();
    assert!(docd.has().held.is_empty());
    stage.app.expect_none(Role::Link, "Take back...");
}

#[test]
fn an_app_that_works_in_a_folder_of_them_is_said_to_close() {
    let (mut stage, _choices, _docd) = on_page(|_, docd| {
        docd.has().held = vec![held("plan.png"), Held { in_place: true, ..held("plans") }];
    });
    stage.app.resize(1040, 900);
    stage.app.click(Role::Link, "Take back...");
    stage.app.settle();
    stage.app.find_containing(Role::Label, "works in a folder of these, so it closes first.");
}

/// The time after which the page asks again.
const NEXT: Duration = Duration::from_secs(3);

#[test]
fn what_the_apps_have_stays_known_when_docd_does_not_say_it_again() {
    let (mut stage, _choices, docd) = on_page(|_, docd| {
        docd.has().held = vec![held("plan.png")];
    });
    docd.has().held_is_kept_back = true;
    stage.app.advance(NEXT);
    stage.app.settle();
    let silent = "Which files the apps can use is not known";
    stage.app.find_containing(Role::Alert, silent);
    stage.app.expect(Role::Link, "Take back...");
    // It is said once, and not again at each question.
    stage.app.click(Role::Button, "Close");
    stage.app.advance(NEXT);
    stage.app.settle();
    stage.app.expect_none(Role::Button, "Close");
}
