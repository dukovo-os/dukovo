// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What AI clients ask of the desktop, as a client calls it, with the window
//! server and actionsd stood in for.

use std::time::Instant;

use dukui::DesktopAct;
use dukui::shell::{Acted, ShellDesktops};
use dukui::testing::{Answer, CallResult};
use notifications::{Action, Notification, Told};
use serde_json::{Value, json};

use super::notes::{asked, came, linked, note, tell_on};
use super::quick::{lines, sessiond};
use super::*;

/// A window of the number `number`, on the second desktop's place `desktop`.
fn window(number: u64, title: &str, desktop: u32) -> ShellWindow {
    ShellWindow {
        id: number,
        number,
        launcher: Some("web".into()),
        title: title.into(),
        screen: Some(ScreenId(1)),
        desktop,
        used: u32::try_from(number).unwrap(),
        ..ShellWindow::default()
    }
}

/// A desktop with two windows, two desktops, and the apps of the test.
fn stage() -> Stage {
    let mut stage = Stage::new(&[]);
    stage.app.set_screen(0, 0, 1280, 800);
    let desktops = ShellDesktops {
        screen: ScreenId(1),
        row: vec![7, 9],
        shown: 0,
        arranged: false,
        layouts: Vec::new(),
    };
    let private = ShellWindow { state: state::PRIVATE, ..window(2, "Secret plans", 1) };
    let list = ShellList { windows: vec![window(1, "News", 0), private], desktops: vec![desktops] };
    stage.app.tell_shell(ShellEvent::Windows(Arc::new(list)));
    stage.app.settle();
    stage.asked();
    stage
}

/// The answer to a call of `command`, with the card said yes to if one
/// shows.
fn call(stage: &mut Stage, command: &str, arguments: Value) -> CallResult {
    let call = stage.app.mcp_call(&format!("desktop.{command}"), arguments);
    if stage.app.card().is_some() {
        stage.app.answer_card(Answer::Allow);
    }
    stage.app.settle();
    call.result()
}

fn screen_name(stage: &mut Stage) -> Value {
    call(stage, "layouts", json!({})).structured().unwrap()[0]["screen"].clone()
}

/// Every command that the window server does, with arguments for it.
fn commands() -> [(&'static str, Value); 13] {
    [
        ("open-app", json!({ "app": "web" })),
        ("show-window", json!({ "window": 1 })),
        ("minimize-window", json!({ "window": 1 })),
        ("move-window", json!({ "window": 1, "desktop": 9 })),
        ("arrange-windows", json!({ "layout": "halves", "windows": [1, 2] })),
        ("new-desktop", json!({})),
        ("switch-desktop", json!({ "desktop": 9 })),
        ("name-desktop", json!({ "desktop": 9, "name": "Taxes" })),
        ("lock", json!({})),
        ("close-window", json!({ "window": 1 })),
        ("restart", json!({})),
        ("shut-down", json!({})),
        ("sign-out", json!({})),
    ]
}

#[test]
fn what_the_window_server_refuses_is_refused_and_nothing_else_is_asked_of_it() {
    for (command, arguments) in commands() {
        let mut stage = stage();
        stage.app.acts_come_to(Acted::Refused);
        let result = call(&mut stage, command, arguments);
        assert!(result.is_error(), "{command}: {result:?}");
        assert!(result.text().contains("does not allow"), "{command}: {result:?}");
        let asked = stage.asked();
        assert!(matches!(*asked, [ShellRequest::Act(_)]), "{command}: {asked:?}");
    }
}

#[test]
fn a_command_of_a_client_asks_the_window_server_for_its_acts_alone() {
    for (command, arguments) in commands() {
        let mut stage = stage();
        let sessiond = sessiond(&stage, |_| "ok\n");
        let result = call(&mut stage, command, arguments);
        assert!(result.is_ok(), "{command}: {result:?}");
        let asked = stage.asked();
        assert!(matches!(*asked, [ShellRequest::Act(_)]), "{command}: {asked:?}");
        assert_eq!(lines(&sessiond), [""; 0], "{command}");
    }
}

#[test]
fn an_app_that_did_not_open_is_said() {
    let mut stage = stage();
    stage.app.acts_come_to(Acted::NotOpened);
    let result = call(&mut stage, "open-app", json!({ "app": "web" }));
    assert!(result.text().contains("did not open"), "{result:?}");
}

#[test]
fn the_card_holds_the_acts_and_names_the_desktop_by_its_own_number() {
    let mut stage = stage();
    let screen = screen_name(&mut stage).as_str().unwrap().to_owned();
    let _call = stage.app.mcp_call("desktop.move-window", json!({ "window": 1, "desktop": 9 }));
    let card = stage.app.card().unwrap();
    let to = dukui::DesktopPlace { screen, number: 9 };
    assert_eq!(card.acts, [DesktopAct::MoveToDesktop { window: 1, to }]);
}

#[test]
fn what_is_always_asked_is_asked_whatever_was_relaxed() {
    for command in ["close-window", "restart", "shut-down", "sign-out", "set-do-not-disturb"] {
        let mut stage = stage();
        stage.app.relax_for_client("Test", &format!("desktop.{command}"));
        let arguments = match command {
            "close-window" => json!({ "window": 1 }),
            "set-do-not-disturb" => json!({ "on": true }),
            _ => json!({}),
        };
        let _call = stage.app.mcp_call(&format!("desktop.{command}"), arguments);
        assert!(stage.app.card().is_some(), "{command}");
    }
}

#[test]
fn what_is_the_desktop_s_own_goes_the_way_of_the_person_s_press() {
    let mut stage = stage();
    let sessiond = sessiond(&stage, |_| "ok\n");
    stage.app.acts_come_to(Acted::Yours);
    assert!(call(&mut stage, "lock", json!({})).is_ok());
    assert!(call(&mut stage, "sign-out", json!({})).is_ok());
    assert_eq!(lines(&sessiond), ["lock", "sign-out"]);
    let before = stage.open();
    let result = call(&mut stage, "restart", json!({}));
    assert!(result.is_ok(), "{result:?}");
    // The dialog about unsaved work, which the person answers.
    assert_eq!(stage.open(), before + 1);
    assert_eq!(lines(&sessiond).len(), 2);
}

#[test]
fn a_desktop_s_name_is_kept_by_the_desktop() {
    let mut stage = stage();
    stage.app.acts_come_to(Acted::Yours);
    assert!(call(&mut stage, "name-desktop", json!({ "desktop": 9, "name": "Taxes" })).is_ok());
    let desktops = call(&mut stage, "desktops", json!({}));
    assert_eq!(desktops.structured().unwrap()[1]["name"], "Taxes");
}

#[test]
fn a_command_while_the_session_is_locked_is_refused_with_no_card() {
    let mut stage = stage();
    let locked = ShellSession { front: true, locked: true, ..Default::default() };
    stage.app.tell_shell(ShellEvent::Session(locked));
    stage.asked();
    for (command, arguments) in commands() {
        let call = stage.app.mcp_call(&format!("desktop.{command}"), arguments);
        assert!(stage.app.card().is_none(), "{command}");
        assert!(call.result().text().contains("locked"), "{command}");
    }
    assert!(stage.asked().is_empty());
    let windows = call(&mut stage, "window-titles", json!({}));
    assert!(windows.is_error(), "{windows:?}");
}

#[test]
fn a_launcher_of_the_person_s_own_is_not_opened() {
    let mut stage = stage();
    let own = "own/backup";
    let call = stage.app.mcp_call("desktop.open-app", json!({ "app": own }));
    assert!(stage.app.card().is_none());
    assert!(call.result().is_error());
}

#[test]
fn the_screen_gets_no_darker_than_ten_percent() {
    let mut stage = stage();
    let sessiond = sessiond(&stage, |_| "ok\n");
    let dark = call(&mut stage, "set-brightness", json!({ "percent": 5 }));
    assert!(dark.is_error(), "{dark:?}");
    assert!(call(&mut stage, "set-brightness", json!({ "percent": 10 })).is_ok());
    assert_eq!(lines(&sessiond), ["brightness 10%"]);
}

#[test]
fn a_low_volume_is_always_asked_while_the_screen_reader_speaks() {
    for (reader, asked) in [("ok on\n", true), ("ok off\n", false)] {
        let mut stage = stage();
        sessiond(&stage, move |line| if line == "reader" { reader } else { "ok\n" });
        stage.app.relax_for_client("Test", "desktop.set-volume");
        let _call = stage.app.mcp_call("desktop.set-volume", json!({ "percent": 5 }));
        assert_eq!(stage.app.card().is_some(), asked, "{reader}");
    }
}

#[test]
fn the_dark_theme_a_client_turns_is_noted_for_putting_back() {
    let mut stage = stage();
    assert!(call(&mut stage, "set-dark", json!({ "on": false })).is_ok());
    let noted = settings_file::lately::Lately::read(&stage.home).unwrap();
    assert!(matches!(
        noted.notes().last().map(|note| &note.who),
        Some(settings_file::lately::Who::Client { name, .. }) if name == "Test"
    ));
}

#[test]
fn a_look_says_no_title_and_a_private_window_is_not_named() {
    let mut stage = stage();
    let windows = call(&mut stage, "windows", json!({}));
    let text = windows.structured().unwrap().to_string();
    assert!(!text.contains("News") && !text.contains("Secret"), "{text}");
    assert_eq!(windows.structured().unwrap()[1]["desktop"], 9);
    let titles = call(&mut stage, "window-titles", json!({})).structured().unwrap().to_string();
    assert!(titles.contains("News") && titles.contains("A private window"), "{titles}");
    assert!(!titles.contains("Secret"), "{titles}");
}

#[test]
fn notifications_with_codes_are_left_out_and_counted() {
    let mut stage = stage();
    came(&mut stage, note(1, "mail", "Ana", "See you on Thursday"));
    came(&mut stage, note(2, "mail", "Bank", "Your code is 482913"));
    let call_ = stage.app.mcp_call("desktop.notifications", json!({}));
    let card = stage.app.card().unwrap();
    assert!(card.text.contains("One notification"), "{}", card.text);
    stage.app.answer_card(Answer::Allow);
    stage.app.settle();
    let said = call_.result().structured().unwrap().clone();
    assert_eq!(said["left-out"], 1, "{said}");
    assert!(!said.to_string().contains("482913"), "{said}");
    let gone = stage.app.mcp_call("desktop.clear-notifications", json!({ "ids": [2] }));
    assert!(stage.app.card().is_none());
    assert!(gone.result().is_error());
}

#[test]
fn what_a_client_does_with_a_notification_goes_to_notifyd_after_a_yes() {
    let mut stage = stage();
    let notifyd = linked(&mut stage);
    let one = note(1, "mail", "Ana", "See you on Thursday");
    tell_on(&mut stage, 1, Told::Notification(Box::new(one)));
    assert!(call(&mut stage, "clear-notifications", json!({ "ids": [1] })).is_ok());
    let requests = asked(&mut stage, &notifyd);
    assert!(requests.contains(&notifications::Request::Clear { ids: vec![1] }), "{requests:?}");
}

#[test]
fn sixty_windows_are_listed_in_a_moment() {
    let mut stage = stage();
    stage.windows((1..=60).map(|number| window(number, "A page", 0)).collect());
    stage.app.settle();
    stage.app.relax_for_client("Test", "desktop.windows");
    let began = Instant::now();
    let windows = stage.app.mcp_call("desktop.windows", json!({}));
    stage.app.settle();
    let took = began.elapsed();
    assert_eq!(windows.result().structured().unwrap().as_array().unwrap().len(), 60);
    // Unoptimized, with the stand-ins around it.
    assert!(took.as_millis() < 100, "{took:?}");
}

#[test]
fn each_quick_setting_is_asked_about_as_its_row_says() {
    for (word, class) in crate::for_clients::QUICK {
        let mut stage = stage();
        let arguments = match word {
            "volume" | "brightness" => json!({ "percent": 50 }),
            "power-mode" => json!({ "mode": "saver" }),
            _ => json!({ "on": true }),
        };
        let _call = stage.app.mcp_call(&format!("desktop.set-{word}"), arguments);
        let card = stage.app.card().unwrap();
        assert_eq!(card.relaxable, class == crate::for_clients::Class::Changes, "{word}");
    }
}

/// What a client is told of the desktop is paid for at each turn of a
/// conversation: every name, description and argument, counted as words of
/// 1.3 tokens each.
#[test]
fn the_list_of_the_desktop_is_under_2500_tokens() {
    let list = include_str!("../../../commands/desktop.toml");
    let told = list.lines().take_while(|line| !line.starts_with("[types."));
    let words = told.flat_map(|line| line.split(|c: char| !c.is_alphanumeric()));
    let words = words.filter(|word| !word.is_empty()).count();
    assert!(words * 13 / 10 < 2500, "{words} words");
}

#[test]
fn a_command_with_no_act_asks_nothing_of_the_window_server() {
    let others = [
        ("set-volume", json!({ "percent": 50 })),
        ("set-brightness", json!({ "percent": 50 })),
        ("set-power-mode", json!({ "mode": "saver" })),
        ("set-dark", json!({ "on": false })),
        ("set-do-not-disturb", json!({ "on": true })),
        ("answer-notification", json!({ "id": 1, "text": "Yes" })),
        ("press-notification-button", json!({ "id": 1, "button": "play" })),
        ("clear-notifications", json!({ "ids": [1] })),
    ];
    for (command, arguments) in others {
        let mut stage = stage();
        sessiond(&stage, |_| "ok\n");
        let _notifyd = linked(&mut stage);
        let one = Notification {
            reply: Some("Reply".into()),
            actions: vec![Action { id: "play".into(), label: "Play".into(), does: None }],
            ..note(1, "mail", "Ana", "Are we on?")
        };
        tell_on(&mut stage, 1, Told::Notification(Box::new(one)));
        stage.app.settle();
        stage.asked();
        let result = call(&mut stage, command, arguments);
        assert!(result.is_ok(), "{command}: {result:?}");
        let asked = stage.asked();
        // The dark theme changes the colors, which the desktop hears of from
        // the window server and asks nothing for.
        assert!(asked.is_empty(), "{command}: {asked:?}");
    }
}
