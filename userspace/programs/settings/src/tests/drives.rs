// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page Drives and phones, with drives of the test's own.

use file_work::drives::{Drive, Kind, List, State as Is, Whose};

use super::storage::{authd, drive};
use super::*;

/// A drive called `name` that is `whose`, with the number that is its name.
fn stick(name: &str, whose: Whose) -> Drive {
    let place = format!("/volumes/{name}");
    let number = Some(name.to_owned());
    Drive { number, whose, ..drive(Some(name), &place, Kind::Usb, Is::Open) }
}

/// The page on a computer where the drives with `numbers` are for everyone
/// and these are plugged in.
fn on_drives(numbers: &[&str], drives: Vec<Drive>) -> Stage {
    let folder = Folder::with("", "");
    let files = folder.files();
    fs::create_dir_all(files.computer.docd.parent().unwrap()).unwrap();
    fs::write(&files.computer.drives.list, List { drives }.write()).unwrap();
    let everyone = json!({"drives": {"everyone": numbers}});
    fs::write(&files.files.0, everyone.to_string()).unwrap();
    let mut stage = Stage::opened(folder);
    stage.go("Drives and phones");
    stage
}

fn mine() -> Whose {
    Whose::Person(sysapi::process::uid())
}

#[test]
fn the_page_of_the_drives_as_it_is_drawn() {
    let family = stick("Family disk", Whose::Everyone);
    let mut stage = on_drives(&["Family disk"], vec![family, stick("SANDISK", mine())]);
    stage.app.resize(1040, 690);
    stage.until(|app| app.has(Role::Label, "Family disk"));
    stage.app.snapshot("drives");
    stage.app.check_accessibility();
}

#[test]
fn what_is_done_when_something_is_plugged_in_is_chosen() {
    let mut stage = on_drives(&[], vec![]);
    for (what, chosen, key, word) in [
        ("Sticks and drives", "Open it in Atlas", "drives.stick", "open"),
        ("Phones and cameras", "Bring in its photos", "drives.phone", "photos"),
        ("Discs", "Do nothing", "drives.disc", "nothing"),
    ] {
        stage.app.click(Role::ComboBox, what);
        stage.app.click(Role::ListItem, chosen);
        stage.app.settle();
        assert_eq!(stage.folder.has(Key::Files(key)), Some(json!(word)));
    }
    stage.app.expect(Role::Label, "To add a drive, plug it in first.");
}

#[test]
fn a_drive_is_opened_to_everyone_and_taken_back_by_an_administrator() {
    let away = "1A2B-3C4D";
    let family = stick("Family disk", Whose::Everyone);
    let numbers = ["Family disk", away];
    let mut stage = on_drives(&numbers, vec![family, stick("SANDISK", mine())]);
    stage.app.resize(1040, 900);
    stage.until(|app| app.has(Role::Label, "Family disk"));
    let line = format!("Drive {away}");
    stage.app.expect(Role::Label, &line);

    // It can only be taken back where it is plugged in.
    let take_back = |of: &str| (of.to_owned(), 0_usize);
    assert!(!stage.app.find_id(take_back(&format!("number/{away}"))).is_enabled());
    let asked = authd(&stage, "ok\n");
    stage.app.find_id(take_back("Family disk")).perform(Action::Default);
    stage.until(|_| asked.is_finished());
    let ask = |name: &str, everyone| {
        format!("{{\"everyone\":{{\"name\":\"{name}\",\"everyone\":{everyone}}}}}")
    };
    assert!(asked.join().unwrap().contains(&ask("Family disk", false)));

    let socket = stage.folder.files().computer.authd;
    fs::remove_file(socket).unwrap();
    let asked = authd(&stage, "no {\"in-use\":[{\"name\":\"Terminal\",\"process\":4}]}\n");
    stage.app.click(Role::PopupButton, "Add a drive...");
    stage.app.click(Role::MenuItem, "SANDISK");
    stage.until(|app| app.has(Role::Alert, "Terminal is using SANDISK"));
    assert!(asked.join().unwrap().contains(&ask("SANDISK", true)));
}
