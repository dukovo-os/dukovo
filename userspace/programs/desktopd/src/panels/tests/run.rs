// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Run box, and the launchers of the person's own that it makes.

use std::os::unix::fs::PermissionsExt;

use launchers::own::{self, Own as Launch};
use launchers::run::Command;

use super::*;
use crate::run::{PERSONAL, Ran};

/// What ran before in these tests, the last one first, with how many days
/// ago.
const RAN: [(&str, u64); 3] = [("./backup-photos.sh", 0), ("network show", 1), ("log -f", 9)];

/// Makes `home` one with the system's commands, a script and [`RAN`].
fn furnish(home: &Path) {
    crate::first_time::shown(home).unwrap();
    fs::create_dir_all(home.join("commands")).unwrap();
    fs::create_dir_all(home.join("Backups")).unwrap();
    let commands = ["terminal", "network", "netlog", "log", "watch", "man"];
    let commands = commands.map(|name| home.join("commands").join(name));
    for program in commands.into_iter().chain([home.join("backup-photos.sh")]) {
        fs::write(&program, "").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    }
    // The noon that a test's clock begins at.
    let now: DateTime = "2026-12-12T12:00:00Z".parse().unwrap();
    let now = now.since(crate::desk::from_seconds(0)).as_secs();
    let ran = RAN.map(|(line, days)| Ran { line: line.into(), at: now - days * 86_400 });
    let history = home.join(PERSONAL);
    fs::create_dir_all(history.parent().unwrap()).unwrap();
    fs::write(history, serde_json::json!({ "ran": ran }).to_string()).unwrap();
}

fn stage() -> Stage {
    Stage::made("{}", furnish)
}

/// Opens the box with its key, for the test to go on with it.
fn open(stage: &mut Stage) {
    stage.key(ShellKeyKind::Run, 0);
    stage.app.settle();
    stage.app.window(2);
    stage.app.settle();
    stage.asked();
}

fn opened() -> Stage {
    let mut stage = stage();
    open(&mut stage);
    stage
}

/// A command that was asked for.
#[derive(Debug, PartialEq)]
struct Started {
    token: u32,
    words: Vec<String>,
    launcher: String,
    terminal: bool,
    how: How,
}

/// The commands asked for since the last call.
fn started(stage: &mut Stage) -> Vec<Started> {
    let runs = stage.asked().into_iter().filter_map(|request| match request {
        ShellRequest::Run { token, command, launcher, terminal, how } => {
            let words = Command::unseal(&*command).unwrap().words;
            Some(Started { token, words, launcher, terminal, how })
        }
        _ => None,
    });
    runs.collect()
}

/// The one command that was asked for.
fn one(stage: &mut Stage) -> Started {
    let mut started = started(stage);
    assert_eq!(started.len(), 1, "{started:?}");
    started.remove(0)
}

fn answer(stage: &mut Stage, token: u32, refused: Option<&str>) {
    let refused = refused.map(str::to_owned);
    stage.app.tell_shell(ShellEvent::Launched { token, refused });
}

/// What is said under the field.
fn said_of(stage: &mut Stage) -> String {
    stage.app.find(Role::TextField, "Command").description()
}

/// The lines of the history's file.
fn kept(stage: &mut Stage) -> Vec<String> {
    stage.app.settle();
    let text = fs::read(stage.home.join(PERSONAL)).unwrap();
    let file: serde_json::Value = serde_json::from_slice(&text).unwrap();
    let ran = file["ran"].as_array().unwrap().iter();
    ran.map(|ran| ran["line"].as_str().unwrap().to_owned()).collect()
}

/// The launchers of the person's own.
fn own_of(stage: &mut Stage) -> Vec<Launch> {
    stage.app.settle();
    let (own, wrong) = own::read(&stage.home.join(own::PERSONAL));
    assert_eq!(wrong, Vec::<String>::new());
    own
}

#[test]
fn an_empty_box_waits_for_a_command() {
    let mut stage = Stage::new(&[]);
    open(&mut stage);
    stage.app.snapshot("run-empty");
}

#[test]
fn the_box_shows_what_ran_before() {
    pictures("run", stage, open);
}

#[test]
fn the_box_shows_what_goes_on_from_what_is_typed() {
    let mut stage = opened();
    stage.app.type_text("net");
    stage.app.press("Down");
    stage.app.settle();
    stage.app.snapshot("run-completes");
}

#[test]
fn a_command_that_is_not_there_is_said_in_the_box() {
    let mut stage = opened();
    stage.app.type_text("nettwork show");
    stage.app.press("Enter");
    stage.app.settle();
    assert_eq!(started(&mut stage), []);
    assert_eq!(stage.open(), 3);
    assert_eq!(said_of(&mut stage), "There is no program called nettwork.");
    stage.app.snapshot("run-not-there");
    // It goes as soon as something else is typed.
    stage.app.type_text("s");
    assert_ne!(said_of(&mut stage), "There is no program called nettwork.");
}

#[test]
fn a_folder_that_is_typed_opens_in_atlas_and_closes_the_box() {
    for line in ["Backups", "~/Backups", "./Backups/", "~"] {
        let mut stage = opened();
        stage.app.type_text(line);
        stage.app.press("Enter");
        stage.app.settle();
        let asked = stage.asked();
        assert!(!asked.iter().any(|asked| matches!(asked, ShellRequest::Run { .. })), "{line}");
        let opens = asked.into_iter().find_map(|request| match request {
            ShellRequest::Launch { launcher, task, folder, .. } => Some((launcher, task, folder)),
            _ => None,
        });
        // A name without a slash is a program's.
        if line == "Backups" {
            assert_eq!((opens, stage.open()), (None, 3));
            assert_eq!(said_of(&mut stage), "There is no program called Backups.");
            continue;
        }
        let folder = if line == "~" { stage.home.clone() } else { stage.home.join("Backups") };
        let (launcher, task, opened) = opens.unwrap();
        assert_eq!((launcher.as_str(), task.as_deref()), ("atlas", Some("here")), "{line}");
        assert_eq!(opened, Some(folder));
        assert_eq!(stage.open(), 2, "the box closes");
        assert_eq!(kept(&mut stage)[0], line);
    }
}

#[test]
fn enter_starts_what_is_typed_once_and_the_box_closes_when_it_started() {
    let mut stage = opened();
    stage.app.type_text("./backup-photos.sh 'a b'");
    stage.app.press("Enter");
    stage.app.press("Enter");
    let asked = one(&mut stage);
    assert_eq!(asked.words, ["./backup-photos.sh", "a b"]);
    assert_eq!((asked.terminal, asked.how), (false, How::Person));
    assert_eq!(asked.launcher, "");
    assert_eq!(stage.open(), 3);
    answer(&mut stage, asked.token, None);
    assert_eq!(stage.open(), 2);
    assert_eq!(kept(&mut stage)[..2], ["./backup-photos.sh 'a b'", "./backup-photos.sh"]);
}

#[test]
fn the_keys_choose_the_terminal_and_the_administrator() {
    let all = [
        ("Enter", "backup", false, How::Person),
        ("Shift+Enter", "backup", true, How::Person),
        ("Ctrl+Shift+Enter", "backup", false, How::Administrator),
        ("Enter", "log -f", true, How::Person),
        ("Enter", "terminal", false, How::Person),
    ];
    for (keys, line, terminal, how) in all {
        let mut stage = opened();
        let line = if line == "backup" { "./backup-photos.sh" } else { line };
        stage.app.type_text(line);
        stage.app.press(keys);
        let asked = one(&mut stage);
        assert_eq!((asked.terminal, asked.how), (terminal, how), "{keys} {line}");
    }
}

#[test]
fn who_is_no_administrator_starts_nothing_as_one() {
    let person = Person { administrator: false, ..Stage::person() };
    let mut stage = Stage::seated(person, "{}", furnish);
    open(&mut stage);
    stage.app.type_text("log");
    stage.app.press("Ctrl+Shift+Enter");
    assert!(started(&mut stage).iter().all(|asked| asked.how == How::Person));
}

#[test]
fn a_refusal_shows_in_the_box_which_stays() {
    let mut stage = opened();
    stage.app.type_text("./gone.sh");
    stage.app.press("Enter");
    let asked = one(&mut stage);
    answer(&mut stage, asked.token, Some("There is no file ./gone.sh."));
    assert_eq!(stage.open(), 3);
    assert_eq!(said_of(&mut stage), "There is no file ./gone.sh.");
    assert_eq!(kept(&mut stage).len(), RAN.len());
    // It can be asked again.
    stage.app.press("Enter");
    one(&mut stage);
}

#[test]
fn the_arrows_choose_what_ran_before_and_enter_starts_it() {
    let mut stage = opened();
    stage.app.press("Down");
    stage.app.press("Down");
    assert_eq!(stage.said(), "network show");
    stage.app.press("Enter");
    let asked = one(&mut stage);
    assert_eq!((asked.words, asked.terminal), (vec!["network".into(), "show".into()], true));
}

#[test]
fn tab_completes_and_then_goes_on_to_the_buttons() {
    let mut stage = opened();
    stage.app.type_text("network s");
    stage.app.press("Tab");
    assert_eq!(stage.app.find(Role::TextField, "Command").value(), "network show");
    stage.app.press("Tab");
    assert!(!stage.app.find(Role::TextField, "Command").has_focus());
}

#[test]
fn a_folder_is_completed_into() {
    let mut stage = opened();
    stage.app.type_text("log ./B");
    stage.app.settle();
    stage.app.press("Tab");
    assert_eq!(stage.app.find(Role::TextField, "Command").value(), "log ./Backups/");
}

#[test]
fn an_app_is_started_by_its_name() {
    let mut stage = opened();
    stage.app.type_text("calculator");
    stage.app.press("Enter");
    assert_eq!(stage.launched(), [launch("calculator")]);
    assert_eq!(stage.open(), 2);
}

#[test]
fn a_command_typed_with_a_space_before_it_leaves_no_trace() {
    let mut stage = opened();
    stage.app.type_text(" log");
    stage.app.press("Enter");
    let asked = one(&mut stage);
    answer(&mut stage, asked.token, None);
    assert_eq!(kept(&mut stage), RAN.map(|(line, _)| line));
}

#[test]
fn a_rows_menu_has_all_that_can_be_done_with_its_command() {
    let mut stage = opened();
    stage.app.press("Down");
    stage.app.press("Shift+F10");
    stage.app.settle();
    let lines = [
        "Run",
        "Run in a terminal",
        "Run as administrator",
        "Add to Super menu",
        "Remove from this list",
        "Clear the list",
    ];
    for line in lines {
        stage.app.find(Role::MenuItem, line);
    }
    stage.app.click(Role::MenuItem, "Remove from this list");
    assert_eq!(kept(&mut stage), ["network show", "log -f"]);
    stage.app.press("Down");
    stage.app.press("Shift+F10");
    stage.app.click(Role::MenuItem, "Clear the list");
    assert_eq!(kept(&mut stage), Vec::<String>::new());
}

#[test]
fn cancel_escape_and_the_cross_close_the_box_with_nothing_started() {
    for close in ["Cancel", "Close", "Escape"] {
        let mut stage = opened();
        stage.app.type_text("log");
        if close == "Escape" {
            stage.app.press(close);
        } else {
            stage.app.click(Role::Button, close);
        }
        assert_eq!(stage.open(), 2, "{close}");
        assert_eq!(started(&mut stage), [], "{close}");
    }
}

#[test]
fn run_in_the_super_buttons_menu_and_in_the_search_open_the_box() {
    let mut stage = stage();
    stage.app.right_click(Role::PopupButton, "Super menu");
    stage.app.click(Role::MenuItem, "Run...");
    assert_eq!(stage.open(), 3);
    // One desktop runs on a thread at a time.
    drop(stage);
    let mut stage = self::stage();
    stage.menu();
    stage.app.type_text("run");
    stage.app.press("Enter");
    assert_eq!(stage.open(), 3);
    stage.app.window(2);
    stage.app.find(Role::TextField, "Command");
}

/// Adds the script to the Super menu from the box, and closes that.
fn added() -> Stage {
    let mut stage = opened();
    // The box keeps room for as many rows as it ever offered. What is in the
    // home folder is read beside the test, so it is waited for, as it comes
    // between two keys of a person.
    stage.app.type_text("./");
    stage.app.settle();
    stage.app.type_text("backup-photos.sh");
    stage.app.click(Role::Button, "Add to Super menu");
    stage.app.settle();
    stage
}

#[test]
fn add_to_super_menu_makes_a_launcher_there_with_no_window_opened() {
    let mut stage = added();
    stage.app.expect(Role::Label, "Added.");
    // The keyboard is in the field again.
    assert!(stage.app.find(Role::TextField, "Command").has_focus());
    stage.app.snapshot("run-added");
    let own = own_of(&mut stage);
    assert_eq!(own.len(), 1);
    assert_eq!((own[0].file.as_str(), own[0].name.as_str()), ("backup-photos", "Backup photos"));
    assert_eq!(own[0].command.words, ["./backup-photos.sh"]);
    let pins = stage.settings()["super_menu"]["pinned"].clone();
    assert!(pins.as_array().unwrap().contains(&"own/backup-photos".into()), "{pins}");
    // It starts as any app, for its own button on the taskbar.
    stage.app.press("Escape");
    stage.menu();
    stage.asked();
    stage.app.type_text("backup");
    stage.app.press("Enter");
    let asked = one(&mut stage);
    assert_eq!(asked.launcher, "own/backup-photos");
    assert_eq!(asked.words, ["./backup-photos.sh"]);
}

/// Has the desk hear of what changed on disk, and then look at it as it does
/// once the change has been quiet.
fn heard(stage: &mut Stage) {
    stage.app.run(DeskCommand::Settings);
    stage.app.run(DeskCommand::SettingsOnceQuiet);
    stage.app.settle();
}

#[test]
fn a_launcher_that_another_program_writes_shows_and_goes() {
    let mut stage = stage();
    let command = Command { folder: String::new(), words: vec!["log".into()] };
    let own = Launch::of(command, true, &[]);
    let folder = stage.home.join(own::PERSONAL);
    stage.menu();
    stage.app.type_text("log");
    stage.app.expect_none(Role::ListItem, "Log, App");
    own::write(&folder, &own).unwrap();
    heard(&mut stage);
    stage.app.expect(Role::ListItem, "Log, App");
    own::remove(&folder, &own.file).unwrap();
    heard(&mut stage);
    stage.app.expect_none(Role::ListItem, "Log, App");
}

/// Removes the launcher that [`added`] made, by its menu.
fn removed() -> Stage {
    let mut stage = added();
    stage.app.press("Escape");
    stage.menu();
    stage.app.type_text("backup photos");
    stage.app.click(Role::Button, "Add to the desktop");
    stage.app.settle();
    assert!(on_the_desktop(&mut stage));
    stage.menu();
    stage.app.type_text("backup photos");
    // The last line of what can be done with it is below the edge.
    stage.app.scroll(Role::Button, "Open", dukui::layout::Vector::new(0.0, 60.0));
    stage.app.click(Role::Button, "Remove");
    stage.app.settle();
    stage
}

/// Whether the launcher that [`added`] made has an icon on the desktop.
fn on_the_desktop(stage: &mut Stage) -> bool {
    let icons = stage.settings()["icons"]["items"].clone();
    icons.as_array().is_some_and(|all| all.iter().any(|it| it["launcher"] == "own/backup-photos"))
}

#[test]
fn a_removed_launcher_takes_its_pins_with_it_and_undo_puts_all_back() {
    let mut stage = removed();
    assert_eq!(own_of(&mut stage), []);
    let pinned = |stage: &mut Stage| {
        let pins = stage.settings()["super_menu"]["pinned"].clone();
        pins.as_array().unwrap().iter().position(|pin| pin == "own/backup-photos")
    };
    assert_eq!(pinned(&mut stage), None);
    assert!(!on_the_desktop(&mut stage));
    assert_eq!(stage.open(), 3);
    stage.app.window(2);
    stage.app.snapshot("notice-removed");
    stage.app.click(Role::Button, "Undo");
    assert_eq!(own_of(&mut stage).len(), 1);
    assert!(pinned(&mut stage).is_some());
    assert!(on_the_desktop(&mut stage));
    assert_eq!(stage.open(), 2);
}

#[test]
fn a_removed_launcher_can_be_put_back_for_ten_seconds() {
    let mut stage = removed();
    stage.app.advance(Duration::from_secs(9));
    assert_eq!(stage.open(), 3);
    stage.app.advance(Duration::from_secs(2));
    assert_eq!(stage.open(), 2);
}

#[test]
fn a_refusal_after_the_box_closed_is_said_in_a_notice() {
    let mut stage = opened();
    stage.app.type_text("./gone.sh");
    stage.app.press("Enter");
    let asked = one(&mut stage);
    stage.app.press("Escape");
    assert_eq!(stage.open(), 2);
    answer(&mut stage, asked.token, Some("There is no file ./gone.sh."));
    assert_eq!(stage.open(), 3);
    stage.app.window(2);
    stage.app.expect(Role::Label, "There is no file ./gone.sh.");
}

#[test]
fn a_key_that_an_app_cannot_be_started_by_says_why_and_starts_nothing() {
    for (keys, why) in [
        ("Shift+Enter", "Zed opens its own window, and does not run in a terminal."),
        ("Ctrl+Shift+Enter", "Zed cannot run as administrator."),
    ] {
        let mut stage = opened();
        // An app of a bundle, which cannot run as administrator.
        stage.apps(vec![Launcher {
            id: "org.example.zed/main".into(),
            name: "Zed".into(),
            listed: true,
            ..Launcher::default()
        }]);
        stage.app.type_text("zed");
        stage.app.press(keys);
        assert_eq!(stage.launched(), [], "{keys}");
        assert_eq!(stage.open(), 3, "{keys}");
        assert_eq!(said_of(&mut stage), why, "{keys}");
    }
}
