// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A sign-in and a sign-out as the desktop goes through them.

use super::dialogs::serve;
use super::*;
use crate::menus::Action;

/// What starts `ids` quietly, in order.
fn quietly(ids: &[&str]) -> Vec<(String, How)> {
    ids.iter().map(|&id| (id.to_owned(), How::Quiet)).collect()
}

/// A desktop at a sign-in with the settings `settings`, after a session in
/// which `open` had windows and which ended with a sign-out if
/// `signed_out`.
fn sign_in(settings: &str, open: &[&str], signed_out: bool) -> Stage {
    sign_in_with(settings, open, signed_out, Vec::new())
}

/// The same with `apps` installed.
fn sign_in_with(settings: &str, open: &[&str], signed_out: bool, apps: Vec<Launcher>) -> Stage {
    let note = serde_json::json!({ "open": open, "signed_out": signed_out }).to_string();
    let mut stage = Stage::made(settings, |home| {
        crate::first_time::shown(home).unwrap();
        fs::create_dir_all(home.join(".run")).unwrap();
        fs::write(home.join(crate::startup::NOTE), note).unwrap();
    });
    stage.apps(apps);
    stage
}

/// Every start that follows, one every 200 ms.
fn starts(stage: &mut Stage) -> Vec<(String, How)> {
    let mut starts = Vec::new();
    for _ in 0..10 {
        stage.app.advance(Duration::from_millis(200));
        stage.app.settle();
        starts.extend(stage.launched());
    }
    starts
}

const STARTUP: &str = r#"{"session": {"startup": ["notes", "gone", "music", "web"],
    "startup_off": ["music"]}}"#;

#[test]
fn what_was_open_starts_first_then_the_startup_apps_quietly_one_every_200_ms_none_twice() {
    let mut stage = sign_in(STARTUP, &["web", "paint"], true);
    assert_eq!(starts(&mut stage), quietly(&["web", "paint", "notes"]));
}

#[test]
fn an_installed_app_that_starts_by_itself_is_started_as_its_manifest_says() {
    let id = |name: &str| format!("org.example.{name}/main");
    let settings = serde_json::json!({"session": {"startup": [id("zed"), id("yak"), "notes"]}});
    let app = |name: &str| Launcher { id: id(name), listed: true, ..Launcher::default() };
    let apps = vec![app("zed"), app("yak")];
    let mut stage = sign_in_with(&settings.to_string(), &[&id("yak")], true, apps);
    let mut asked = Vec::new();
    for _ in 0..5 {
        stage.app.advance(Duration::from_millis(200));
        stage.app.settle();
        asked.extend(stage.asked());
    }
    let ways = asked.into_iter().filter_map(|request| match request {
        ShellRequest::Launch { launcher, task, .. } => Some((launcher, task)),
        _ => None,
    });
    let by_itself = Some("@sign-in".to_owned());
    // One that was open comes back as it was, and a program has no manifest.
    let expected = [(id("yak"), None), (id("zed"), by_itself), ("notes".to_owned(), None)];
    assert_eq!(ways.collect::<Vec<_>>(), expected);
}

#[test]
fn an_app_of_another_maker_with_the_id_of_one_that_starts_does_not_start_by_itself() {
    let id = |name: &str| format!("org.example.{name}/main");
    let app = |name: &str, maker: u32| Launcher {
        id: id(name),
        listed: true,
        maker,
        ..Launcher::default()
    };
    // Zed was replaced by another's Zed, and the first maker's Yak came back
    // after another's that started as well.
    let startup = [id("zed"), "org.example.yak~2/main".to_owned(), id("yak"), id("ant")];
    let settings = serde_json::json!({"session": {"startup": startup}});
    let apps = vec![app("zed", 1), app("yak", 0)];
    let mut stage = sign_in_with(&settings.to_string(), &[], true, apps);
    assert_eq!(starts(&mut stage), quietly(&[&id("yak")]));
    drop(stage);
    let startup = ["org.example.zed~2/main".to_owned(), id("yak")];
    let settings = serde_json::json!({"session": {"startup": startup}});
    let apps = vec![app("zed", 1), app("yak", 2)];
    let mut stage = sign_in_with(&settings.to_string(), &[], true, apps);
    assert_eq!(starts(&mut stage), quietly(&[&id("zed")]));
}

#[test]
fn with_open_again_off_only_the_startup_apps_start() {
    let settings = r#"{"session": {"open_again": false, "startup": ["notes"]}}"#;
    let mut stage = sign_in(settings, &["paint"], false);
    assert_eq!(starts(&mut stage), quietly(&["notes"]));
    assert_eq!(stage.open(), 2);
}

#[test]
fn after_a_session_without_a_sign_out_the_person_is_asked_first() {
    for (answer, opened) in [("Open them", vec!["paint"]), ("Not now", Vec::new())] {
        let mut stage = sign_in(r#"{"session": {"startup": ["notes"]}}"#, &["paint"], false);
        assert_eq!(starts(&mut stage), quietly(&["notes"]));
        stage.app.window(2);
        stage.app.expect(Role::Button, "Not now");
        stage.app.click(Role::Button, answer);
        assert_eq!(starts(&mut stage), quietly(&opened), "{answer}");
        assert_eq!(stage.open(), 2);
    }
}

#[test]
fn another_notice_does_not_take_the_question_of_what_to_open_away() {
    let mut stage = sign_in("{}", &["paint"], false);
    stage.app.settle();
    stage.app.run(DeskCommand::Done(Err(dukui::Text::verbatim("No."))));
    stage.app.settle();
    stage.app.window(2);
    stage.app.expect(Role::Label, "No.");
    stage.app.click(Role::Button, "Close");
    stage.app.settle();
    stage.app.window(2);
    stage.app.click(Role::Button, "Open them");
    assert_eq!(starts(&mut stage), quietly(&["paint"]));
    assert_eq!(stage.open(), 2);
}

#[test]
fn the_question_of_what_to_open_again() {
    pictures(
        "open-again",
        || sign_in("{}", &["paint", "notes"], false),
        |stage| {
            stage.app.window(2);
        },
    );
}

/// What the note says: whether the person signed out, and what was open.
fn noted(stage: &mut Stage) -> (bool, Vec<String>) {
    stage.app.settle();
    let note = fs::read(stage.home.join(crate::startup::NOTE)).unwrap();
    let note: serde_json::Value = serde_json::from_slice(&note).unwrap();
    let open = serde_json::from_value(note["open"].clone()).unwrap();
    (note["signed_out"] == true, open)
}

/// The window server says whether the session signs out.
fn signs_out(stage: &mut Stage, signing_out: bool) {
    let session = ShellSession { front: true, signing_out, ..Default::default() };
    stage.app.tell_shell(ShellEvent::Session(session));
}

/// The windows come to be of these launchers.
fn has(stage: &mut Stage, launchers: &[&str]) {
    let windows = (1..).zip(launchers).map(|(id, launcher)| window(id, launcher));
    stage.windows(windows.collect());
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|&id| id.to_owned()).collect()
}

#[test]
fn a_sign_out_that_is_asked_for_and_canceled_leaves_the_next_one_to_note_what_is_open_then() {
    let mut stage = sign_in("{}", &[], true);
    let _asked = serve(&stage.home.join("sessiond"), |_| "ok\n".to_owned());
    has(&mut stage, &["notes", "paint"]);
    stage.key(ShellKeyKind::Leave, 0);
    stage.app.window(2);
    stage.app.click(Role::Button, "Shut down");
    // sessiond says yes, and the window server's word is what counts.
    assert_eq!(noted(&mut stage), (false, ids(&["notes", "paint"])));
    signs_out(&mut stage, true);
    has(&mut stage, &["notes"]);
    assert_eq!(noted(&mut stage), (true, ids(&["notes", "paint"])));
    // The window that is left holds it, and the person cancels.
    signs_out(&mut stage, false);
    assert_eq!(noted(&mut stage), (false, ids(&["notes"])));
    has(&mut stage, &["notes", "web"]);
    assert_eq!(noted(&mut stage), (false, ids(&["notes", "web"])));
    signs_out(&mut stage, true);
    has(&mut stage, &["web"]);
    has(&mut stage, &[]);
    assert_eq!(noted(&mut stage), (true, ids(&["notes", "web"])));
}

#[test]
fn a_sign_out_from_the_secure_screen_is_noted_though_the_desktop_did_not_ask_for_it() {
    let mut stage = sign_in("{}", &[], true);
    has(&mut stage, &["notes", "paint"]);
    // The secure screen has the machine's screens.
    let session = ShellSession { signing_out: true, ..Default::default() };
    stage.app.tell_shell(ShellEvent::Session(session));
    has(&mut stage, &["paint"]);
    has(&mut stage, &[]);
    assert_eq!(noted(&mut stage), (true, ids(&["notes", "paint"])));
}

/// A desktop whose window server started again within the session, in which
/// `open` had windows.
fn server_again(open: &[&str]) -> Stage {
    let note = serde_json::json!({ "open": open, "signed_out": false }).to_string();
    let mut stage = Stage::made(STARTUP, |home| {
        crate::first_time::shown(home).unwrap();
        fs::create_dir_all(home.join(".run")).unwrap();
        fs::write(home.join(crate::startup::NOTE), note).unwrap();
        // The session is the stage's, and its window server was another.
        fs::write(home.join(".run").join(crate::startup::MARK), "1 9").unwrap();
    });
    stage.apps(Vec::new());
    stage
}

/// The time passes in which apps come back.
fn returned(stage: &mut Stage) {
    stage.app.advance(crate::startup::RETURNS_WITHIN);
    stage.app.settle();
}

#[test]
fn a_window_server_that_started_again_starts_no_startup_app_and_asks_about_the_open_ones() {
    let mut stage = server_again(&["paint"]);
    assert_eq!(starts(&mut stage), []);
    returned(&mut stage);
    assert_eq!(starts(&mut stage), []);
    stage.app.window(2);
    stage.app.click(Role::Button, "Open them");
    assert_eq!(starts(&mut stage), quietly(&["paint"]));
}

#[test]
fn only_the_apps_that_did_not_come_back_to_another_window_server_are_asked_about() {
    let mut stage = server_again(&["paint", "notes"]);
    // Nothing is asked while an app may still come back.
    assert_eq!(stage.open(), 2);
    has(&mut stage, &["notes"]);
    assert_eq!(starts(&mut stage), []);
    assert_eq!(stage.open(), 2);
    returned(&mut stage);
    stage.app.window(2);
    let words = "The desktop ended before you signed out. These apps were open: Paint.";
    stage.app.expect(Role::Label, words);
    stage.app.click(Role::Button, "Open them");
    assert_eq!(starts(&mut stage), quietly(&["paint"]));
    assert_eq!(stage.open(), 2);
}

#[test]
fn nothing_is_asked_where_every_app_came_back() {
    let mut stage = server_again(&["paint", "notes"]);
    for back in [&["notes"][..], &["notes", "paint"]] {
        has(&mut stage, back);
        assert_eq!(stage.open(), 2);
    }
    returned(&mut stage);
    assert_eq!(starts(&mut stage), []);
    assert_eq!(stage.open(), 2);
    // It is not asked about an app that is closed later either.
    has(&mut stage, &[]);
    returned(&mut stage);
    assert_eq!(stage.open(), 2);
}

#[test]
fn an_app_that_comes_back_late_leaves_the_question_which_goes_with_the_last() {
    let mut stage = server_again(&["paint", "notes"]);
    returned(&mut stage);
    assert_eq!(stage.open(), 3);
    has(&mut stage, &["paint"]);
    stage.app.settle();
    stage.app.window(2);
    let words = "The desktop ended before you signed out. These apps were open: Notes.";
    stage.app.expect(Role::Label, words);
    // An answer about both, given as the first came, opens the other alone.
    let both = crate::desk::StartupCommand::OpenAgain(ids(&["paint", "notes"]));
    stage.app.run(DeskCommand::Startup(both));
    assert_eq!(starts(&mut stage), quietly(&["notes"]));
    has(&mut stage, &["paint", "notes"]);
    stage.app.settle();
    assert_eq!(stage.open(), 2);
}

#[test]
fn a_question_that_waits_behind_another_notice_does_not_come_back_once_its_apps_have() {
    let mut stage = server_again(&["paint"]);
    returned(&mut stage);
    stage.app.run(DeskCommand::Done(Err(dukui::Text::verbatim("No."))));
    stage.app.settle();
    has(&mut stage, &["paint"]);
    stage.app.window(2);
    stage.app.expect(Role::Label, "No.");
    stage.app.click(Role::Button, "Close");
    stage.app.settle();
    assert_eq!(stage.open(), 2);
}

#[test]
fn a_shut_down_has_the_switch_and_notes_that_the_person_left() {
    let mut stage = sign_in("{}", &[], true);
    let _asked = serve(&stage.home.join("sessiond"), |_| "ok\n".to_owned());
    stage.windows(vec![window(1, "notes")]);
    stage.app.settle();
    stage.key(ShellKeyKind::Leave, 0);
    stage.app.window(2);
    assert!(stage.app.find(Role::CheckBox, "Open my apps again").is_checked());
    stage.app.click(Role::CheckBox, "Open my apps again");
    assert_eq!(stage.settings()["session"]["open_again"], false);
    stage.app.click(Role::Button, "Shut down");
    stage.app.settle();
    signs_out(&mut stage, true);
    let note = fs::read_to_string(stage.home.join(crate::startup::NOTE)).unwrap();
    assert_eq!(note, r#"{"signed_out":true,"open":["notes"]}"#);
}

#[test]
fn an_app_s_menu_marks_it_to_start_at_a_sign_in_and_takes_the_mark_back() {
    let mut stage = Stage::with(r#"{"super_menu": {"pinned": ["notes"]}}"#);
    for marked in [serde_json::json!(["notes"]), serde_json::json!([])] {
        if stage.open() == 2 {
            stage.menu();
        }
        stage.app.right_click(Role::ListItem, "Notes");
        stage.app.click(Role::CheckMenuItem, "Start it when I sign in");
        assert_eq!(stage.settings()["session"]["startup"], marked);
    }
}

#[test]
fn change_it_opens_the_launcher_s_own_row_and_remove_takes_its_startup_mark() {
    let settings = r#"{"super_menu": {"pinned": ["own/notes-server"]},
        "session": {"startup": ["own/notes-server"]}}"#;
    let mut stage = Stage::made(settings, |home| {
        crate::first_time::shown(home).unwrap();
        let own = launchers::own::Own {
            file: "notes-server".into(),
            name: "Notes server".into(),
            command: launchers::run::Command { folder: String::new(), words: vec!["serve".into()] },
            ..launchers::own::Own::default()
        };
        launchers::own::write(&home.join(launchers::own::PERSONAL), &own).unwrap();
    });
    stage.menu();
    stage.app.right_click(Role::ListItem, "Notes server");
    stage.app.click(Role::MenuItem, "Change...");
    stage.app.settle();
    let asked = stage.asked().into_iter().find_map(|request| match request {
        ShellRequest::Launch { launcher, task, .. } => Some((launcher, task)),
        _ => None,
    });
    let row = Some("added-by-you/notes-server".to_owned());
    assert_eq!(asked, Some(("settings".to_owned(), row)));
    stage.app.run(DeskCommand::Do(Action::Remove("own/notes-server".into())));
    assert_eq!(stage.settings()["session"]["startup"], serde_json::json!([]));
}
