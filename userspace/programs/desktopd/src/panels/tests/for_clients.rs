// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What AI clients ask of the desktop, as a client calls it, with the window
//! server and actionsd stood in for.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use dukui::DesktopAct;
use dukui::shell::{Acted, ShellDesktops};
use dukui::testing::{Answer, CallResult, TestCall};
use notifications::{Action, Asker, Change, Notification, Request, Switch, Told};
use serde_json::{Value, json};

use super::notes::{came, linked, note, tell_on};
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
fn commands() -> [(&'static str, Value); 15] {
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
        ("ask-for-picture", json!({ "reason": "To see the error" })),
        ("put-on-clipboard", json!({ "text": "Milk, eggs, bread" })),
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
fn a_person_who_gives_no_picture_is_told_of_as_that() {
    let mut stage = stage();
    stage.app.acts_come_to(Acted::Declined);
    let result = call(&mut stage, "ask-for-picture", json!({ "reason": "To see the error" }));
    assert!(result.is_error(), "{result:?}");
    assert_eq!(result.text(), "The person gave no picture.");
}

#[test]
fn a_picture_is_asked_for_with_a_reason_that_fits_the_card() {
    for reason in [String::new(), "  ".into(), "a".repeat(401)] {
        let mut stage = stage();
        let asking = stage.app.mcp_call("desktop.ask-for-picture", json!({ "reason": reason }));
        assert!(stage.app.card().is_none(), "{reason}");
        assert!(asking.result().is_error(), "{reason}");
        assert!(stage.asked().is_empty(), "{reason}");
    }
}

#[test]
fn a_text_for_the_clipboard_is_one_that_the_card_can_show() {
    for text in [String::new(), "a".repeat((64 << 10) + 1)] {
        let mut stage = stage();
        let asking = stage.app.mcp_call("desktop.put-on-clipboard", json!({ "text": text }));
        assert!(stage.app.card().is_none(), "{} bytes", text.len());
        assert!(asking.result().is_error(), "{} bytes", text.len());
        assert!(stage.asked().is_empty(), "{} bytes", text.len());
    }
    let mut stage = stage();
    let text = "a".repeat(64 << 10);
    let _call = stage.app.mcp_call("desktop.put-on-clipboard", json!({ "text": text }));
    assert_eq!(stage.app.card().unwrap().acts, [DesktopAct::PutOnClipboard { text }]);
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
    let always = [
        "close-window",
        "restart",
        "shut-down",
        "sign-out",
        "set-do-not-disturb",
        "ask-for-picture",
    ];
    for command in always {
        let mut stage = stage();
        stage.app.relax_for_client("Test", &format!("desktop.{command}"));
        let arguments = match command {
            "close-window" => json!({ "window": 1 }),
            "set-do-not-disturb" => json!({ "on": true }),
            "ask-for-picture" => json!({ "reason": "To see the error" }),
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
fn a_lock_and_a_sign_out_that_sessiond_refuses_are_no_success() {
    let mut stage = stage();
    sessiond(&stage, |_| "error the screen is held\n");
    stage.app.acts_come_to(Acted::Yours);
    for command in ["lock", "sign-out"] {
        let result = call(&mut stage, command, json!({}));
        assert!(result.is_error(), "{command}: {result:?}");
        assert!(result.text().contains("the screen is held"), "{command}: {result:?}");
    }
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
fn a_low_volume_is_always_asked_unless_the_screen_reader_is_known_to_be_off() {
    for (reader, asked) in [("ok on\n", true), ("ok off\n", false), ("error busy\n", true)] {
        let mut stage = stage();
        sessiond(&stage, move |line| if line == "reader" { reader } else { "ok\n" });
        stage.app.relax_for_client("Test", "desktop.set-volume");
        let _call = stage.app.mcp_call("desktop.set-volume", json!({ "percent": 5 }));
        assert_eq!(stage.app.card().is_some(), asked, "{reader}");
    }
}

#[test]
fn what_takes_high_contrast_away_is_always_asked_and_says_so() {
    let mut stage = stage();
    stage.app.relax_for_client("Test", "desktop.set-dark");
    let look = ShellLook { scheme: Scheme::HighContrast, text_size: 100 };
    stage.app.tell_shell(ShellEvent::Look(look));
    let _call = stage.app.mcp_call("desktop.set-dark", json!({ "on": true }));
    let card = stage.app.card().expect("the person is asked");
    assert!(card.text.contains("High contrast"), "{}", card.text);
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
fn what_the_person_changes_beside_a_client_is_not_noted_as_the_clients() {
    let mut stage = stage();
    let file = stage.home.join(settings_file::windows::PERSONAL);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    // The person's own program holds the file as the client's call comes, and
    // writes another setting before it lets go.
    let (holds, held) = std::sync::mpsc::channel();
    let theirs = std::thread::spawn({
        let file = file.clone();
        move || {
            settings_file::change(&file, |_| {
                holds.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(400));
                Ok(Some(r#"{ "windows": { "gaps": false } }"#.to_owned()))
            })
        }
    });
    held.recv().unwrap();
    assert!(call(&mut stage, "set-dark", json!({ "on": false })).is_ok());
    theirs.join().unwrap().unwrap();
    let noted = settings_file::lately::Lately::read(&stage.home).unwrap();
    let keys: Vec<_> = noted.notes().iter().flat_map(|note| &note.keys).collect();
    let [only] = keys[..] else { panic!("{keys:?}") };
    assert_eq!(only.key, ["look", "theme"]);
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

/// A title says what a window holds, as its picture does.
#[test]
fn a_window_that_the_person_keeps_out_of_recordings_has_no_title_for_a_client() {
    let mut stage = stage();
    let kept = ShellWindow { state: state::KEPT_OUT, ..window(1, "Bank", 0) };
    let list = ShellList { windows: vec![kept, window(2, "News", 0)], ..ShellList::default() };
    stage.app.tell_shell(ShellEvent::Windows(Arc::new(list)));
    stage.app.settle();
    for query in ["windows", "window-titles"] {
        let said = call(&mut stage, query, json!({})).structured().unwrap().to_string();
        assert!(!said.contains("Bank"), "{query}: {said}");
    }
    let titles = call(&mut stage, "window-titles", json!({})).structured().unwrap().to_string();
    assert!(titles.contains("A private window") && titles.contains("News"), "{titles}");
}

#[test]
fn a_client_hears_that_the_person_is_busy_and_may_try_again() {
    let mut stage = stage();
    stage.app.acts_come_to(Acted::Busy);
    let result = call(&mut stage, "minimize-window", json!({ "window": 1 }));
    assert!(result.is_error() && result.text().contains("Busy"), "{result:?}");
    assert!(result.text().contains("Try again"), "{result:?}");
}

#[test]
fn notifications_with_codes_are_left_out_and_counted_on_the_card_alone() {
    let mut stage = stage();
    came(&mut stage, note(1, "mail", "Ana", "See you on Thursday"));
    came(&mut stage, note(2, "mail", "Bank", "Your code is 482913"));
    let call_ = stage.app.mcp_call("desktop.notifications", json!({}));
    let card = stage.app.card().unwrap();
    assert!(card.text.contains("One notification"), "{}", card.text);
    stage.app.answer_card(Answer::Allow);
    stage.app.settle();
    let said = call_.result().structured().unwrap().clone();
    let told: Vec<_> = said.as_array().unwrap().iter().map(|note| &note["id"]).collect();
    assert_eq!(told, [&json!("1")], "nothing says that there is another: {said}");
    let gone = stage.app.mcp_call("desktop.clear-notifications", json!({ "ids": [2] }));
    assert!(stage.app.card().is_none());
    assert!(gone.result().is_error());
}

#[test]
fn what_a_client_does_with_a_notification_goes_to_notifyd_after_a_yes() {
    let mut stage = stage();
    let asked = answers(linked(&mut stage), |_| Some(Told::Done));
    one_note(&mut stage);
    let clears = Request::Clear { ids: vec![1] };
    let call = stage.app.mcp_call("desktop.clear-notifications", json!({ "ids": [1] }));
    assert!(!asked.lock().unwrap().contains(&clears), "the person said nothing yet");
    stage.app.answer_card(Answer::Allow);
    assert!(until_done(&mut stage, &call).is_ok());
    let asked = asked.lock().unwrap();
    assert!(asked.contains(&clears), "{asked:?}");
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
        let _call = stage.app.mcp_call(&format!("desktop.set-{word}"), sets(word));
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
        let notifyd = linked(&mut stage);
        answers(notifyd, |_| Some(Told::Done));
        one_note(&mut stage);
        stage.asked();
        let call = stage.app.mcp_call(&format!("desktop.{command}"), arguments);
        stage.app.answer_card(Answer::Allow);
        let result = until_done(&mut stage, &call);
        assert!(result.is_ok(), "{command}: {result:?}");
        let asked = stage.asked();
        // The dark theme changes the colors, which the desktop hears of from
        // the window server and asks nothing for.
        assert!(asked.is_empty(), "{command}: {asked:?}");
    }
}

/// A notification with a reply and a button, from Ana.
fn one_note(stage: &mut Stage) {
    let one = Notification {
        reply: Some("Reply".into()),
        actions: vec![Action { id: "play".into(), label: "Play".into(), does: None }],
        ..note(1, "mail", "Ana", "Are we on?")
    };
    tell_on(stage, 1, Told::Notification(Box::new(one)));
    stage.app.settle();
}

/// Plays notifyd at the other end of `stream`, which answers each request with
/// what `told` says of it, in the order they came, and hangs up at one that it
/// says nothing of. Returns what it was asked so far.
fn answers(stream: UnixStream, told: fn(&Request) -> Option<Told>) -> Arc<Mutex<Vec<Request>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&asked);
    thread::spawn(move || {
        let mut to = stream.try_clone().unwrap();
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { return };
            let request = serde_json::from_str(&line).unwrap();
            let Some(answer) = told(&request) else { return };
            heard.lock().unwrap().push(request);
            if writeln!(to, "{}", serde_json::to_string(&answer).unwrap()).is_err() {
                return;
            }
        }
    });
    asked
}

/// Turns the desktop until `call`, whose end hangs on another thread, ends.
#[track_caller]
fn until_done(stage: &mut Stage, call: &TestCall) -> CallResult {
    let until = Instant::now() + Duration::from_secs(20);
    while !call.is_done() {
        assert!(Instant::now() < until, "it does not end");
        thread::sleep(Duration::from_millis(1));
        stage.app.settle();
    }
    call.result()
}

/// What notifyd is asked for a client.
fn of_notifyd() -> [(&'static str, Value); 4] {
    [
        ("answer-notification", json!({ "id": 1, "text": "Yes" })),
        ("press-notification-button", json!({ "id": 1, "button": "play" })),
        ("clear-notifications", json!({ "ids": [1] })),
        ("set-do-not-disturb", json!({ "on": true })),
    ]
}

/// The desktop of [`stage`] with one notification, and the answer to a call of
/// `command` that the person allowed, with a notifyd that says `told`.
fn asked_of_notifyd(
    command: &str,
    arguments: Value,
    told: fn(&Request) -> Option<Told>,
) -> (Stage, CallResult) {
    let mut stage = stage();
    answers(linked(&mut stage), told);
    one_note(&mut stage);
    let call = stage.app.mcp_call(&format!("desktop.{command}"), arguments);
    stage.app.answer_card(Answer::Allow);
    let result = until_done(&mut stage, &call);
    (stage, result)
}

/// Whether the desktop asks `request` by itself.
fn is_its_own(request: &Request) -> bool {
    matches!(request, Request::FullScreen { .. } | Request::Seen | Request::Picture { .. })
}

fn how_many_are_kept() -> usize {
    dukui::Shared::<crate::notes::Notes>::of_app().get().kept().len()
}

#[test]
fn what_the_notifications_say_is_done_is_done_and_goes_from_the_desktop() {
    for (command, arguments) in of_notifyd() {
        let (_stage, result) = asked_of_notifyd(command, arguments, |_| Some(Told::Done));
        assert!(result.is_ok(), "{command}: {result:?}");
        let left = usize::from(command == "set-do-not-disturb");
        assert_eq!(how_many_are_kept(), left, "{command}");
    }
}

#[test]
fn a_refusal_of_the_notifications_is_what_the_client_hears_and_nothing_goes() {
    for (command, arguments) in of_notifyd() {
        let (_stage, result) = asked_of_notifyd(command, arguments, |request| {
            let refusal = Told::Error("there is no notification 1".into());
            Some(if is_its_own(request) { Told::Done } else { refusal })
        });
        assert!(result.is_error(), "{command}");
        let why = "This was not done: there is no notification 1.";
        assert_eq!(result.text(), why, "{command}");
        assert_eq!(how_many_are_kept(), 1, "{command}");
    }
}

#[test]
fn a_client_does_not_wait_for_notifications_that_are_gone() {
    let arguments = json!({ "ids": [1] });
    let hangs_up = |request: &Request| is_its_own(request).then_some(Told::Done);
    let (mut stage, result) = asked_of_notifyd("clear-notifications", arguments.clone(), hangs_up);
    let no_answer = "The notifications did not answer, so this may not have happened.";
    assert_eq!(result.text(), no_answer);
    // The next is told at once that there is nobody to ask.
    let result = call(&mut stage, "clear-notifications", arguments);
    let nobody = "The notifications cannot be reached just now. Nothing was changed.";
    assert_eq!(result.text(), nobody);
}

/// The arguments of the command that sets the quick setting `word`.
fn sets(word: &str) -> Value {
    match word {
        "volume" | "brightness" => json!({ "percent": 50 }),
        "power-mode" => json!({ "mode": "saver" }),
        _ => json!({ "on": true }),
    }
}

/// The services that keep the power mode and do not disturb say in Settings who
/// changed them.
#[test]
fn a_service_that_keeps_who_changed_its_setting_is_told_which_client_did() {
    let mut stage = stage();
    let asked = sessiond(&stage, |_| "ok\n");
    let result = call(&mut stage, "set-power-mode", sets("power-mode"));
    assert!(!result.is_error(), "{}", result.text());
    let line = lines(&asked).pop().unwrap();
    let client = Asker::of(line.strip_prefix("power-mode saver by ").unwrap()).unwrap();
    assert_eq!(client.name(), "Test");

    let notifyd = linked(&mut stage);
    let heard = answers(notifyd, |_| Some(Told::Done));
    let turns = stage.app.mcp_call("desktop.set-do-not-disturb", sets("do-not-disturb"));
    stage.app.answer_card(Answer::Allow);
    until_done(&mut stage, &turns);
    let change = Change::DoNotDisturbFor { to: Switch::On, client };
    assert!(heard.lock().unwrap().contains(&Request::Set { change }));
}

#[test]
fn a_change_that_no_note_can_put_back_says_so_on_its_card() {
    for (word, _) in crate::for_clients::QUICK {
        let mut stage = stage();
        let _call = stage.app.mcp_call(&format!("desktop.set-{word}"), sets(word));
        let text = stage.app.card().unwrap().text;
        let has_none = ["volume", "brightness"].contains(&word);
        assert_eq!(text.contains("does not list it"), has_none, "{word}: {text}");
    }
}

/// Settings has the volume on no row that a client finds, and shows the
/// brightness, the power mode and do not disturb on rows without a key, which a
/// client can only have shown to the person.
#[test]
fn a_quick_setting_has_the_class_of_the_same_row_of_settings() {
    use crate::for_clients::{Class, QUICK};
    let rows = include_str!("../../../../settings/src/ai/classes.txt");
    let class_of = |row: &str| {
        let of = |line: &str| Some(line.strip_prefix(row)?.strip_prefix(": ")?.to_owned());
        rows.lines().find_map(of)
    };
    for (word, class) in QUICK {
        let (row, by_key) = match word {
            "volume" => {
                assert!(!rows.contains("volume"), "it has a row: which class is it?");
                continue;
            }
            "brightness" => ("display: display/brightness", false),
            "power-mode" => ("power: power/power", false),
            "dark" => ("colors: look.theme", true),
            "do-not-disturb" => ("notifications: notifications/notifications", false),
            other => panic!("{other} is new: which row of Settings is it?"),
        };
        let same = match class {
            _ if !by_key => "Read",
            Class::Changes => "Change",
            Class::AlwaysAsked => "Ask",
        };
        assert_eq!(class_of(row).as_deref(), Some(same), "{word}");
    }
}
