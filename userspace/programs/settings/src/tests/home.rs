// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Home: what it says of the computer and what needs the person, what was
//! changed lately, and the pages used last.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use dukui::access::Role;
use dukui::prelude::Scheme;
use dukui::testing::{Direction, Variants};
use notifications::{Change, Quiet, Settings, Turned, Why};
use serde_json::json;
use settings_file::lately::{OfComputer, Who, note, note_computer};

use super::{FURTHER, Folder, Stage, notifyd, served};
use crate::computer::tests::program;
use crate::key::Key;

/// A fixed time for a note, so that a picture stays as it is.
const AT: u64 = 1_790_000_000;

const SIZE: Key = Key::Desktop("taskbar.size");

/// A folder in which a client of a long name has made the taskbar larger, an
/// update waits, and the disk is failing.
fn lived_in() -> Folder {
    let folder = Folder::with(r#"{"taskbar": {"size": 48}}"#, "");
    let paths = folder.files().computer;
    let client = Who::Client {
        key: "k".into(),
        name: "The helper that runs in the terminal of the study".into(),
        call: None,
    };
    let after = fs::read_to_string(&folder.files().desktop.1).unwrap();
    note(folder.path(), "desktop.json", &client, AT, Some("{}"), &after).unwrap();
    fs::create_dir_all(paths.release.parent().unwrap()).unwrap();
    fs::write(&paths.release, "PRETTY_NAME=\"Dukovo 1.8.0\"\n").unwrap();
    fs::write(&paths.model, "Inspiron 15\n").unwrap();
    fs::write(&paths.updates, "kernel 1.8.1\n").unwrap();
    fs::create_dir_all(&paths.disk_health).unwrap();
    let failing = r#"{"disk": "sda", "model": "Old disk", "verdict": "failing"}"#;
    fs::write(paths.disk_health.join("sda.json"), failing).unwrap();
    folder
}

fn at_home(folder: Folder) -> Stage {
    let mut stage = Stage::opened(folder);
    stage.go("Home");
    stage
}

#[test]
fn home_says_what_needs_the_person_and_puts_a_change_back() {
    let mut stage = at_home(lived_in());
    stage.app.expect(Role::Heading, "Needs you");
    stage.app.find_containing(Role::Group, "Old disk");
    stage.app.check_accessibility();
    stage.app.click(Role::Button, "Put back Size");
    stage.app.settle();
    assert_eq!(stage.folder.has(SIZE), None, "the person's file has no size again");
}

#[test]
fn an_app_s_update_and_a_restart_set_for_tonight_need_nobody() {
    for told in ["org.example.water 2.0\n", "tonight 03:30\nkernel 1.8.1\n", ""] {
        let folder = Folder::with("", "");
        let updates = folder.files().computer.updates;
        fs::create_dir_all(updates.parent().unwrap()).unwrap();
        fs::write(updates, told).unwrap();
        let mut stage = at_home(folder);
        stage.app.expect_none(Role::Heading, "Needs you");
    }
}

#[test]
fn the_pages_used_last_are_named_until_the_person_has_them_forgotten() {
    let mut stage = Stage::new();
    stage.go("Home");
    stage.app.click(Role::Button, "Taskbar");
    stage.app.settle();
    assert!(stage.is_on("Taskbar"));
    stage.go("Home");
    stage.app.click(Role::Link, "Forget what I did");
    stage.app.settle();
    stage.app.expect_none(Role::Heading, "You were here last");
}

/// The home of an administrator, for whose computer an update waits. What the
/// terminal is started with goes to the file `ran`.
fn with_an_update() -> Stage {
    let folder = lived_in();
    let files = folder.files();
    let me = sysapi::process::uid();
    fs::write(&files.computer.household.passwd, format!("alex:x:{me}:{me}::/users/alex:/s\n"))
        .unwrap();
    fs::write(&files.computer.household.group, format!("{}:x:10:alex\n", accounts::ADMINS))
        .unwrap();
    fs::create_dir_all(&files.launchers.1).unwrap();
    let launcher = "../../launchers/updates.toml";
    let launcher = Path::new(env!("CARGO_MANIFEST_DIR")).join(launcher);
    fs::copy(launcher, files.launchers.1.join("updates.toml")).unwrap();
    let ran = folder.path().join("ran");
    program(
        &files.computer.terminal,
        &format!("echo \"$*\" > '{0}.new'; mv '{0}.new' '{0}'", ran.display()),
    );
    at_home(folder)
}

#[test]
fn an_administrator_updates_and_restarts_from_home_and_is_asked_first() {
    let mut stage = with_an_update();
    let ran = stage.folder.path().join("ran");
    for (chooses, restarts) in [("Cancel", false), ("Update and restart", true)] {
        stage.app.click(Role::Button, "Restart now…");
        stage.app.settle();
        stage.app.find_containing(Role::Label, "Your apps are asked to save first.");
        assert!(!ran.exists(), "nothing runs before the answer");
        stage.app.click(Role::Button, chooses);
        stage.app.settle();
        stage.app.expect_none(Role::Label, "Your apps are asked to save first.");
        if restarts {
            stage.until(|_| ran.exists());
        }
    }
    let elevate = stage.folder.files().computer.elevate;
    let words = format!("{} /system/commands/update apply --restart --tell\n", elevate.display());
    assert_eq!(fs::read_to_string(ran).unwrap(), words);
}

#[test]
fn who_is_no_administrator_reads_of_the_update_and_has_no_button_for_it() {
    let mut stage = at_home(lived_in());
    stage.app.find_containing(Role::Group, "A system update is ready");
    stage.app.expect_none(Role::Button, "Restart now…");
    let computer = stage.folder.files().computer;
    let people = "alex:x:1000:1000::/users/alex:/s\nben:x:1001:1001::/users/ben:/s\n";
    fs::write(&computer.household.passwd, people).unwrap();
    fs::write(&computer.household.group, format!("{}:x:10:alex\n", accounts::ADMINS)).unwrap();
    let are = [1000, 1001, 1002].map(|uid| computer.is_administrator(uid));
    assert_eq!(are, [true, false, false]);
}

#[test]
fn all_changes_are_a_page_under_home() {
    let mut stage = at_home(lived_in());
    stage.app.click(Role::Link, "All changes of the last 30 days");
    stage.app.settle();
    assert!(stage.is_on("All changes of the last 30 days"));
    stage.app.expect_none(Role::Heading, "Needs you");
}

#[test]
fn home_as_it_is_drawn() {
    let mut stage = at_home(Folder::with("", ""));
    stage.app.snapshot("home-empty");
    drop(stage);
    let mut stage = at_home(lived_in());
    stage.app.snapshot("home");
    let looks = Variants::one(Scheme::Light, 100, Direction::RightToLeft).union(Variants::one(
        Scheme::Dark,
        200,
        Direction::LeftToRight,
    ));
    stage.app.snapshot_in("home-looks", looks.as_checksums());
    stage.app.resize(620, 690);
    stage.app.settle();
    stage.app.snapshot_in("home-narrow", FURTHER);
}

/// Changes of each kind: a client's call of two files, the person's two and
/// an administrator's.
fn busy() -> Folder {
    let folder = Folder::with(r#"{"taskbar": {"size": 48}}"#, "");
    let client = Who::Client { key: "k".into(), name: "Terminal's client".into(), call: Some(7) };
    let size = |from: u32, to: u32| {
        (
            json!({"taskbar": {"size": from}}).to_string(),
            json!({"taskbar": {"size": to}}).to_string(),
        )
    };
    let put = |who: &Who, at, (before, after): (String, String)| {
        note(folder.path(), "desktop.json", who, at, Some(&before), &after).unwrap();
    };
    put(&Who::Person, AT - 800_000, size(32, 40));
    put(&Who::Administrator { is_person: false }, AT - 90_000, size(40, 44));
    put(&Who::Person, AT - 9_000, size(44, 46));
    put(&client, AT, size(46, 48));
    let colors = r#"{"colors": {"on": false}}"#;
    fs::write(&folder.files().windows.1, colors).unwrap();
    note(folder.path(), "windowd.json", &client, AT, Some("{}"), colors).unwrap();
    let paths = folder.files().computer;
    fs::create_dir_all(paths.updates.parent().unwrap()).unwrap();
    fs::write(&paths.updates, "kernel 1.8.1\n").unwrap();
    folder
}

#[test]
fn home_with_changes_of_each_kind_is_as_it_is_drawn() {
    let mut stage = at_home(busy());
    stage.app.snapshot("home-busy");
    let looks = Variants::one(Scheme::Light, 100, Direction::LeftToRight)
        .union(Variants::one(Scheme::Light, 100, Direction::RightToLeft))
        .union(Variants::one(Scheme::Dark, 200, Direction::LeftToRight))
        .union(Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight));
    stage.app.snapshot_in("home-busy-looks", looks.as_checksums());
    stage.app.resize(620, 690);
    stage.app.settle();
    stage.app.snapshot_in("home-busy-narrow", FURTHER);
}

#[test]
fn a_change_of_the_person_s_has_no_pill_and_one_that_was_changed_again_stays() {
    let folder = Folder::with("", "");
    let after = json!({"taskbar": {"size": 56}}).to_string();
    note(folder.path(), "desktop.json", &Who::Person, AT, Some("{}"), &after).unwrap();
    let mut stage = at_home(folder);
    let back = stage.app.find(Role::Button, "Put back Size");
    let why = "It was changed again since, or what it was is not known.";
    assert_eq!((back.is_enabled(), back.reason()), (false, why.to_owned()));
}

#[test]
fn a_change_of_the_whole_computer_s_stays_and_says_who_changes_it() {
    let folder = Folder::with("", "");
    let client = Who::Client { key: "k".into(), name: "Helper".into(), call: None };
    let sleep =
        OfComputer { key: "power.sleep".into(), from: Some("off".into()), to: "7200".into() };
    note_computer(folder.path(), &client, AT, &[sleep]).unwrap();
    let mut stage = at_home(folder);
    let back = stage.app.find(Role::Button, "Put back Sleep, plugged in");
    let why = "It is the whole computer's. An administrator changes it on its page.";
    assert_eq!((back.is_enabled(), back.reason()), (false, why.to_owned()));
}

#[test]
fn what_a_client_set_in_one_call_is_one_line_and_goes_back_as_one() {
    let folder = Folder::with(r#"{"taskbar": {"size": 48}}"#, "");
    fs::write(&folder.files().windows.1, r#"{"colors": {"on": false}}"#).unwrap();
    let client = Who::Client { key: "k".into(), name: "Helper".into(), call: Some(7) };
    for (file, path) in
        [("desktop.json", &folder.files().desktop.1), ("windowd.json", &folder.files().windows.1)]
    {
        let after = fs::read_to_string(path).unwrap();
        note(folder.path(), file, &client, AT, Some("{}"), &after).unwrap();
    }
    let mut stage = at_home(folder);
    stage.app.find_containing(Role::Group, "Taskbar: Size 40 to 48");
    stage.app.click(Role::Button, "Put back Colors I tell apart poorly");
    stage.app.settle();
    assert_eq!(stage.folder.has(SIZE), None, "the other file's change went back too");
}

/// The power mode and do not disturb stand in no file: the services that keep
/// them say who changed them, and put them back.
#[test]
fn what_services_keep_is_listed_with_who_changed_it_and_goes_back_there() {
    let folder = Folder::with("{}", "");
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let changed = json!({
        "at": now - 60, "from": "balanced", "to": "saver",
        "client": {"key": "0f", "name": "Helper"},
    });
    let said = json!({"profile": "power-saver", "may_change": true, "changed": changed});
    let asked = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&asked);
    served(&folder.files().computer.sessiond, move |line| {
        heard.lock().unwrap().push(line.to_owned());
        if line == "power-mode" { format!("ok {said}") } else { "ok".to_owned() }
    });
    let mut settings = Settings::default();
    let quiet = &mut settings.do_not_disturb;
    quiet.now = Some(Quiet { why: Why::Person, until: None });
    let at = i64::try_from(now).unwrap() - 120;
    quiet.turned = Some(Turned { at, was_on: false, client: None });
    let kept = notifyd(&folder, settings);

    let mut stage = at_home(folder);
    stage.until(|app| app.has(Role::Button, "Put back Power mode"));
    let _ = stage.app.find_containing(Role::Group, "Balanced to Saver");
    // Any program can say that name: it is shown as what was said.
    stage.app.expect_none(Role::Label, "Helper");
    stage.app.expect(Role::Label, "“Helper”, as a program said");
    let _ = stage.app.find_containing(Role::Group, "off to on");
    stage.app.click(Role::Button, "Put back Power mode");
    stage.until(|_| asked.lock().unwrap().contains(&"power-mode balanced".to_owned()));
    stage.app.click(Role::Button, "Put back Do not disturb");
    stage.until(|app| !app.has(Role::Button, "Put back Do not disturb"));
    assert_eq!(kept.lock().unwrap().1, [Change::DoNotDisturbBack]);
}
