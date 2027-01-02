// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The dialogs before the machine shuts down or an app is uninstalled,
//! with sessiond and bundled played by sockets of the test's.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::sync::mpsc;

use super::*;

/// The bundle's app of these tests.
const APP: &str = "org.example.zed/main";

/// Answers each request to the socket `at` with what `answer` makes of its
/// line; the lines come out of the receiver.
pub(super) fn serve(
    at: &Path,
    answer: impl Fn(&str) -> String + Send + 'static,
) -> mpsc::Receiver<String> {
    let listener = UnixListener::bind(at).unwrap();
    let (heard, asked) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            (&stream).write_all(answer(&line).as_bytes()).unwrap();
            if heard.send(line).is_err() {
                return;
            }
        }
    });
    asked
}

/// The next request that came, but those for facts.
fn request(asked: &mpsc::Receiver<String>) -> String {
    loop {
        let line = asked.recv_timeout(Duration::from_secs(10)).unwrap();
        if !line.starts_with("info\t") {
            return line;
        }
    }
}

/// bundled, which knows the app's size and answers its removal with
/// `removal`.
fn bundled(stage: &Stage, removal: &'static str) -> mpsc::Receiver<String> {
    serve(&stage.home.join("bundled"), move |line| {
        if !line.starts_with("info\t") {
            return removal.to_owned();
        }
        let facts = r#"{"bytes": 2500000, "permissions": [], "trust": {"kind": "catalog"}}"#;
        format!("document {}\n{facts}ok facts\n", facts.len())
    })
}

/// Opens the Super menu's dialog that uninstalls the app "Zed", and waits
/// for what bundled says of it: the buttons move down for that.
fn ask_of_zed(stage: &mut Stage) {
    stage.menu();
    stage.app.type_text("zed");
    stage.app.click(Role::Button, "Uninstall...");
    stage.app.window(2);
    stage.app.settle();
}

/// The app "Zed", the person's own or everyone's.
fn zed(everyones: bool) -> Launcher {
    Launcher { id: APP.into(), name: "Zed".into(), listed: true, everyones, ..Launcher::default() }
}

/// The dialog that uninstalls the person's own app, or everyone's.
fn uninstalling(stage: &mut Stage, everyones: bool) {
    stage.apps(vec![zed(everyones)]);
    ask_of_zed(stage);
}

/// bundled, which answers a removal only once the sender lets it.
fn slow_bundled(stage: &Stage) -> (mpsc::Receiver<String>, mpsc::Sender<&'static str>) {
    let (go_on, may) = mpsc::channel();
    let asked = serve(&stage.home.join("bundled"), move |line| {
        if line.starts_with("info\t") {
            return "error not now\n".to_owned();
        }
        may.recv_timeout(Duration::from_secs(10)).unwrap_or("error late\n").to_owned()
    });
    (asked, go_on)
}

/// The dialog before the machine shuts down.
fn leaving() -> Stage {
    let mut stage = Stage::new(&[]);
    stage.key(ShellKeyKind::Leave, 0);
    stage.app.window(2);
    stage
}

#[test]
fn shutting_down_asks_first() {
    pictures(
        "shut-down",
        || Stage::new(&[]),
        |stage| {
            stage.key(ShellKeyKind::Leave, 0);
            stage.app.window(2);
        },
    );
}

#[test]
fn uninstalling_asks_what_becomes_of_the_data() {
    let mut stage = Stage::new(&[]);
    let _asked = bundled(&stage, "ok removed\n");
    uninstalling(&mut stage, false);
    stage.app.settle();
    stage.app.snapshot("uninstall");
}

/// Closes the driven dialog by `close`: its button of that name, or the key.
pub(super) fn close_by(stage: &mut Stage, close: &str) {
    if close == "Escape" {
        stage.app.press(close);
    } else {
        stage.app.click(Role::Button, close);
    }
    assert_eq!(stage.open(), 2, "{close}");
}

#[test]
fn cancel_escape_and_the_cross_close_the_shut_down_dialog() {
    for close in ["Cancel", "Close", "Escape"] {
        close_by(&mut leaving(), close);
    }
}

#[test]
fn cancel_escape_and_the_cross_close_the_uninstall_dialog_with_nothing_removed() {
    for close in ["Cancel", "Close", "Escape"] {
        let mut stage = Stage::new(&[]);
        let asked = bundled(&stage, "ok removed\n");
        uninstalling(&mut stage, false);
        close_by(&mut stage, close);
        assert!(asked.try_iter().all(|line| line.starts_with("info\t")), "{close}");
    }
}

#[test]
fn enter_shuts_down_and_restart_restarts_by_asking_sessiond() {
    for (ask, word) in [(None, "shut-down\n"), (Some("Restart"), "restart\n")] {
        let mut stage = Stage::new(&[]);
        let asked = serve(&stage.home.join("sessiond"), |_| "ok\n".to_owned());
        match ask {
            None => stage.key(ShellKeyKind::Leave, 0),
            Some(line) => {
                stage.menu();
                stage.app.click(Role::PopupButton, "More ways to leave");
                stage.app.click(Role::MenuItem, line);
            }
        }
        stage.app.window(2);
        stage.app.press("Enter");
        assert_eq!(request(&asked), word);
        assert_eq!(stage.open(), 2);
    }
}

#[test]
fn an_app_is_removed_only_once_its_windows_have_closed() {
    let mut stage = Stage::new(&[]);
    let asked = bundled(&stage, "ok removed\n");
    stage.windows(vec![window(7, APP)]);
    uninstalling(&mut stage, false);
    stage.asked();
    stage.app.press("Enter");
    assert!(matches!(stage.asked()[..], [ShellRequest::Close(7)]));
    assert!(asked.try_iter().all(|line| line.starts_with("info\t")));
    stage.windows(Vec::new());
    assert_eq!(request(&asked), "remove\torg.example.zed\tme\tkeep-data\n");
    assert_eq!(stage.open(), 2);
    // What a window says as it closes is said in one that is still there,
    // the taskbar or the desktop.
    let mut said = Vec::new();
    for window in [0, 1] {
        stage.app.window(window);
        said.extend(stage.heard());
    }
    assert!(said.iter().any(|said| said == "Zed was removed"), "{said:?}");
}

#[test]
fn an_app_is_uninstalled_by_the_keyboard_alone() {
    let mut stage = Stage::new(&[]);
    let asked = bundled(&stage, "ok removed\n");
    stage.apps(vec![zed(false)]);
    stage.menu();
    stage.app.type_text("zed");
    // "Edit this menu" is the last line, and "Uninstall..." the one above.
    stage.app.press("Shift+F10 End Up Enter");
    stage.app.window(2);
    stage.app.press("Enter");
    assert_eq!(request(&asked), "remove\torg.example.zed\tme\tkeep-data\n");
}

#[test]
fn the_data_goes_only_when_the_person_says_so() {
    let mut stage = Stage::new(&[]);
    let asked = bundled(&stage, "ok removed\n");
    uninstalling(&mut stage, false);
    stage.app.click(Role::RadioButton, "Delete them too. This cannot be undone.");
    stage.app.click(Role::Button, "Uninstall");
    assert_eq!(request(&asked), "remove\torg.example.zed\tme\tpurge\n");
}

#[test]
fn the_bundles_other_apps_are_named_and_all_are_unpinned_once_they_are_gone() {
    let app = |id: &str, name: &str| Launcher {
        id: id.into(),
        name: name.into(),
        listed: true,
        ..Launcher::default()
    };
    let other = app("org.example.zee/main", "Zee");
    let pins = [APP, "terminal", "org.example.zed/draw", "org.example.zee/main"];
    let session = serde_json::json!({"startup": [APP, "terminal"], "startup_off": [APP]});
    let settings = serde_json::json!({
        "taskbar": {"pinned": pins},
        "icons": {"items": [APP, "terminal"]},
        "session": session,
    });
    let mut stage = Stage::with(&settings.to_string());
    let _asked = bundled(&stage, "ok removed\n");
    stage.apps(vec![app(APP, "Zed"), app("org.example.zed/draw", "Draw"), other.clone()]);
    ask_of_zed(&mut stage);
    stage.app.expect(Role::Label, "This also removes Draw.");
    stage.app.click(Role::Button, "Uninstall");
    assert_eq!(stage.open(), 2);
    let pinned =
        |stage: &mut Stage| stage.settings()["taskbar"]["pinned"].as_array().unwrap().len();
    assert_eq!(pinned(&mut stage), 4, "bundled still lists it");
    stage.apps(vec![other]);
    let left = ["terminal", "org.example.zee/main"];
    assert_eq!(stage.settings()["taskbar"]["pinned"], serde_json::json!(left));
    let icons = serde_json::json!([{"launcher": "terminal"}]);
    assert_eq!(stage.settings()["icons"]["items"], icons, "its icon goes as its pins do");
    let session = serde_json::json!({"startup": ["terminal"], "startup_off": []});
    assert_eq!(stage.settings()["session"], session, "and its place among the startup apps");
}

#[test]
fn an_app_that_went_by_itself_keeps_its_pin() {
    let mut stage = Stage::new(&[APP, "terminal"]);
    stage.apps(Vec::new());
    assert_eq!(stage.settings()["taskbar"]["pinned"], serde_json::json!([APP, "terminal"]));
}

#[test]
fn a_refused_removal_says_why_and_stays() {
    let mut stage = Stage::new(&[]);
    let _asked = bundled(&stage, "error org.example.zed is in use\n");
    uninstalling(&mut stage, false);
    stage.app.click(Role::Button, "Uninstall");
    assert_eq!(stage.said(), "org.example.zed is in use.");
    stage.app.expect(Role::Label, "org.example.zed is in use.");
    stage.app.expect(Role::Button, "Cancel");
    assert!(stage.app.find(Role::Button, "Uninstall").has_focus());
}

#[test]
fn a_double_press_on_uninstall_asks_once_and_calls_nothing_off() {
    let mut stage = Stage::new(&[]);
    let (asked, go_on) = slow_bundled(&stage);
    uninstalling(&mut stage, false);
    stage.app.double_click(Role::Button, "Uninstall");
    stage.app.press("Escape");
    assert_eq!(stage.app.windows(), 3);
    stage.app.expect(Role::Label, "Removing it…");
    go_on.send("ok removed\n").unwrap();
    assert_eq!(request(&asked), "remove\torg.example.zed\tme\tkeep-data\n");
    assert_eq!(stage.open(), 2);
    assert!(asked.try_iter().all(|line| line.starts_with("info\t")));
}

#[test]
fn the_reader_hears_each_step_of_a_removal() {
    let mut stage = Stage::new(&[]);
    let _asked = bundled(&stage, "error org.example.zed is in use\n");
    stage.windows(vec![window(7, APP)]);
    uninstalling(&mut stage, false);
    stage.app.click(Role::Button, "Uninstall");
    stage.windows(Vec::new());
    let heard = stage.heard();
    let steps = &heard[heard.len() - 3..];
    assert_eq!(
        steps,
        [
            "Zed is still open. It is removed once you have closed it.",
            "Removing it…",
            "org.example.zed is in use.",
        ]
    );
}

#[test]
fn a_removal_goes_on_when_the_dialogs_screen_is_gone() {
    let mut stage = Stage::new(&[APP, "terminal"]);
    let (asked, go_on) = slow_bundled(&stage);
    uninstalling(&mut stage, false);
    stage.app.click(Role::Button, "Uninstall");
    // The toolkit's tests wait for what was started before they go on.
    let answers = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        go_on.send("ok removed\n").unwrap();
    });
    stage.app.set_screens(vec![screen(2)]);
    answers.join().unwrap();
    assert_eq!(request(&asked), "remove\torg.example.zed\tme\tkeep-data\n");
    stage.app.window(0);
    stage.apps(Vec::new());
    assert_eq!(stage.settings()["taskbar"]["pinned"], serde_json::json!(["terminal"]));
}

#[test]
fn everyones_app_is_said_to_go_for_all() {
    let mut stage = Stage::new(&[]);
    let _asked = bundled(&stage, "ok removed\n");
    uninstalling(&mut stage, true);
    stage.app.expect_none(Role::RadioButton, "Keep its settings and data");
    let all = "Everyone on this computer has it, and it goes for all of them. Each person's \
               settings and data stay.";
    stage.app.expect(Role::Label, all);
}
