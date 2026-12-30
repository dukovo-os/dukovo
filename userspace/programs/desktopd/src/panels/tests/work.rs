// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop starts because docd says so.

use std::sync::mpsc;

use file_kit::work::Starts;
use file_work::apps::{Asker, Opens, Start, Which, With};
use launchers::openers::choose_request;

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

/// The launcher that the desktop starts itself, about which it `asked` the
/// window server first: a token goes with that.
pub(super) fn opens_here(stage: &mut Stage, asked: &[ShellRequest]) -> String {
    let mut here = asked.iter().filter_map(|ask| match ask {
        ShellRequest::OpenHere { token, launcher } => Some((*token, launcher.clone())),
        _ => None,
    });
    let (token, launcher) = here.next().expect("it asks by which token the app comes in front");
    stage.app.tell_shell(ShellEvent::OpensFor { token, pressed: true, activation: "b1".into() });
    stage.app.settle();
    launcher
}

#[test]
fn an_app_that_cannot_be_started_with_a_file_says_why() {
    let mut stage = Stage::new(&[]);
    let start = Start {
        with: With::of("gone"),
        name: "Meander".into(),
        terminal: false,
        files: vec!["/documents/3/plan.txt".into()],
        asked: None,
    };
    let opened = Ok(Opens { starts: vec![start], left: Vec::new() });
    stage.app.run_unasked(DeskCommand::Work(WorkCommand::Opened(opened)));
    let asked = stage.asked();
    let launches = |ask: &ShellRequest| matches!(ask, ShellRequest::Launch { .. });
    assert!(!asked.iter().any(launches), "the window server starts no app with files");
    assert_eq!(opens_here(&mut stage, &asked), "gone");
    stage.app.window(2);
    stage.app.find_containing(Role::Label, "Meander could not be started");
}

#[test]
fn a_file_is_shown_in_its_folder_by_atlas() {
    let mut stage = Stage::new(&[]);
    let show = Starts::Show { path: "/users/dana/lake.jpg".into(), by: Asker::default() };
    let asked = asks_for(&mut stage, Vec::new(), show);
    let [ShellRequest::OpenFor { token, .. }] = asked[..] else { panic!("{asked:?}") };
    let activation = "b1".to_owned();
    stage.app.tell_shell(ShellEvent::OpensFor { token, pressed: true, activation });
    stage.app.settle();
    // There is no Atlas where the tests run.
    stage.app.window(2);
    stage.app.find_containing(Role::Label, "Atlas could not be started");
}

/// Who asks: the confined app org.draw, with the token `press`.
fn by_draw(press: Option<&str>) -> Asker {
    Asker { app: Some("org.draw".into()), press: press.map(str::to_owned), sent: None }
}

/// The start of an app that is not there where the tests run, which a window
/// tells.
fn gone(asked: Asker) -> Starts {
    Starts::App(Start {
        with: With::of("gone"),
        name: "Meander".into(),
        terminal: false,
        files: vec!["mailto:ana@example.org".into()],
        asked: Some(asked),
    })
}

/// What the window server is asked about `starts` while `windows` are open.
fn asks_for(stage: &mut Stage, windows: Vec<ShellWindow>, what: Starts) -> Vec<ShellRequest> {
    stage.windows(windows);
    let _ = stage.asked();
    starts(stage, what);
    let asked = stage.asked().into_iter();
    asked.filter(|asked| matches!(asked, ShellRequest::OpenFor { .. })).collect()
}

#[test]
fn an_app_has_nothing_shown_or_started_that_the_person_is_not_in() {
    let at_work = |app: &str| with(window(2, app), state::ACTIVE);
    let shows = || Starts::Show { path: "/users/dana/lake.jpg".into(), by: by_draw(Some("a1")) };
    for (what, launcher) in [(shows(), "atlas"), (gone(by_draw(Some("a1"))), "gone")] {
        let mut stage = Stage::new(&[]);
        // A window's own word for its app is not another's.
        let claims = ShellWindow { program: "org.draw".into(), ..at_work("org.play/main") };
        for windows in [
            vec![window(1, "org.draw/main"), at_work("org.play/main")],
            vec![window(1, "org.draw/main")],
            vec![claims],
            Vec::new(),
        ] {
            assert!(asks_for(&mut stage, windows, what.clone()).is_empty());
        }
        let asked = asks_for(&mut stage, vec![at_work("org.draw/main")], what);
        let [ShellRequest::OpenFor { token, launcher: opens, app, press }] = &asked[..] else {
            panic!("{asked:?}")
        };
        assert_eq!((opens.as_str(), app.as_deref()), (launcher, Some("org.draw")));
        assert_eq!(press.as_deref(), Some("a1"), "the window server judges it");
        // Nothing starts before it did.
        stage.app.settle();
        let before = stage.app.windows();
        let opens = |token| ShellEvent::OpensFor { token, pressed: false, activation: "b1".into() };
        stage.app.tell_shell(opens(token + 1));
        stage.app.settle();
        assert_eq!(stage.app.windows(), before);
        stage.app.tell_shell(opens(*token));
        stage.app.settle();
        assert!(stage.app.windows() > before, "it is started, and is not there");
    }
}

#[test]
fn a_program_outside_a_sandbox_is_held_to_its_press_as_well() {
    let mut stage = Stage::new(&[]);
    let asked = asks_for(&mut stage, Vec::new(), gone(Asker::default()));
    assert!(
        matches!(&asked[..], [ShellRequest::OpenFor { app: None, press: None, .. }]),
        "{asked:?}"
    );
}

/// A link of the app `by` that one of two apps opens, which have one name.
fn which(by: Asker) -> Which {
    let apps = ["org.one", "org.two"].map(|id| (With::of(&format!("{id}/main")), "Web".into()));
    let link = "https://example.org/a".into();
    Which { kind: "https".into(), link, apps: apps.into(), asked: by }
}

/// A stage on which the person is in org.draw, which has sent a link that no
/// app has, and what bundled hears, which says `answer` to it.
fn asked_which(answer: &'static str) -> (Stage, mpsc::Receiver<String>) {
    let mut stage = Stage::new(&[]);
    let heard = dialogs::serve(&stage.home.join("bundled"), move |_| answer.to_owned());
    stage.windows(vec![with(window(2, "org.draw/main"), state::ACTIVE)]);
    starts(&mut stage, Starts::Which(which(by_draw(None))));
    stage.app.settle();
    (stage, heard)
}

/// What is said once the card is closed, in the windows that are there: the
/// taskbar, the desktop and the notice of what went wrong.
fn said_after(stage: &mut Stage) -> Vec<String> {
    let mut said = Vec::new();
    for window in 0..stage.open() {
        stage.app.window(window);
        stage.app.expect_none(Role::RadioGroup, "Open links to web pages with");
        said.extend(stage.heard());
    }
    said
}

#[test]
fn a_link_that_no_app_has_opens_with_the_app_that_the_person_chooses() {
    let (mut stage, heard) = asked_which("ok kept\n");
    stage.app.window(2);
    let _ = stage.app.find(Role::Heading, "Open links to web pages with");
    let _ = stage.app.find_containing(Role::Label, "https://example.org/a");
    // Nothing is chosen until the person did, whatever they press.
    assert!(!stage.app.find(Role::Button, "Open").is_enabled());
    stage.app.click(Role::Button, "Open");
    stage.app.settle();
    assert!(heard.try_recv().is_err());
    // Two apps of one name are told apart.
    stage.app.click(Role::RadioButton, "Web (org.two)");
    stage.app.snapshot("which");
    stage.app.click(Role::Button, "Open");
    let line = heard.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(line, choose_request(&["https"], Some("org.two/main"), false));
    stage.app.settle();
    let asked = stage.asked();
    assert_eq!(opens_here(&mut stage, &asked), "org.two/main");
    // It is started, and is not there where the tests run.
    let said = said_after(&mut stage);
    assert!(said.iter().any(|said| said.starts_with("Web could not be started")), "{said:?}");
}

#[test]
fn a_card_that_is_closed_keeps_nothing_and_opens_nothing() {
    for close in ["Cancel", "Escape", "Close"] {
        let (mut stage, heard) = asked_which("ok kept\n");
        assert_eq!(stage.app.windows(), 3);
        stage.app.window(2);
        stage.app.click(Role::RadioButton, "Web (org.one)");
        // One link after another brings no other card, and changes nothing
        // in this one.
        let other = Which { link: "https://example.org/b".into(), ..which(by_draw(None)) };
        starts(&mut stage, Starts::Which(other));
        stage.app.settle();
        assert_eq!(stage.app.windows(), 3);
        stage.app.window(2);
        let _ = stage.app.find_containing(Role::Label, "https://example.org/a");
        dialogs::close_by(&mut stage, close);
        stage.app.settle();
        assert_eq!(stage.app.windows(), 2, "{close}");
        assert!(heard.try_recv().is_err());
        // The next link asks again.
        starts(&mut stage, Starts::Which(which(by_draw(None))));
        stage.app.settle();
        assert_eq!(stage.app.windows(), 3, "{close}");
    }
}

#[test]
fn a_choice_that_is_not_kept_opens_nothing_and_says_why() {
    let (mut stage, _heard) = asked_which("error it does not open them\n");
    stage.app.window(2);
    stage.app.click(Role::RadioButton, "Web (org.one)");
    stage.app.click(Role::Button, "Open");
    let said = said_after(&mut stage).concat();
    assert!(said.contains("was not chosen") && said.contains("it does not open them"), "{said}");
    assert!(!said.contains("could not be started"), "{said}");
}

#[test]
fn an_app_that_the_person_is_not_in_has_no_card() {
    let mut stage = Stage::new(&[]);
    stage.windows(vec![window(1, "org.draw/main")]);
    let before = stage.app.windows();
    starts(&mut stage, Starts::Which(which(by_draw(Some("a1")))));
    stage.app.settle();
    assert_eq!(stage.app.windows(), before);
    // A program outside a sandbox is not held to that.
    starts(&mut stage, Starts::Which(which(Asker::default())));
    stage.app.settle();
    assert_eq!(stage.app.windows(), before + 1);
}
