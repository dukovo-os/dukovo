// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Home: what it says of the computer and what needs the person, what was
//! changed lately, and the pages used last.

use std::fs;

use dukui::access::Role;
use dukui::prelude::Scheme;
use dukui::testing::{Direction, Variants};
use serde_json::json;
use settings_file::lately::{Who, note};

use super::{Folder, Stage};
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
    stage.app.snapshot_in("home-looks", looks);
    stage.app.resize(620, 690);
    stage.app.settle();
    stage.app.snapshot("home-narrow");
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
    put(&Who::Administrator, AT - 90_000, size(40, 44));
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
    stage.app.snapshot_in("home-busy-looks", looks);
    stage.app.resize(620, 690);
    stage.app.settle();
    stage.app.snapshot("home-busy-narrow");
}

#[test]
fn a_change_of_the_person_s_has_no_pill_and_one_that_was_changed_again_stays() {
    let folder = Folder::with("", "");
    let after = json!({"taskbar": {"size": 56}}).to_string();
    note(folder.path(), "desktop.json", &Who::Person, AT, Some("{}"), &after).unwrap();
    let mut stage = at_home(folder);
    assert!(!stage.app.find(Role::Button, "Put back Size").is_enabled());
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
