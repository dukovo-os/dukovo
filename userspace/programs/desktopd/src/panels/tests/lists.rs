// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The list of the volumes, which the sign of the notification area opens.

use file_work::drives::Kind;

use super::notes::{came, note};
use super::quick::{drives, lines, sessiond, stage};
use super::*;
use crate::quick::QuickCommand;

/// Opens the list, for the test to go on in it.
fn open(stage: &mut Stage) {
    stage.app.click(Role::PopupButton, "Sticks and cards");
    stage.app.settle();
    // Not what the disk of the test happens to hold.
    let gb = 1_000_000_000;
    let rooms = [("HOLIDAY", (12 * gb, 32 * gb)), ("CAMERA", (51 * gb, 64 * gb))];
    let rooms = rooms.map(|(name, room)| (name.to_owned(), room));
    stage.app.run(QuickCommand::Rooms(rooms.into()));
    stage.app.window(2);
}

/// Has the volumes be those of `list`.
fn volumes(stage: &mut Stage, list: &[(&str, Kind)]) {
    fs::write(stage.home.join("drives.json"), drives(list)).unwrap();
    stage.app.run(QuickCommand::ReadRooms);
    stage.app.settle();
}

#[test]
fn the_volumes_are_listed_with_open_and_eject() {
    pictures("volumes", stage, open);
}

#[test]
fn an_eject_says_nothing_itself_where_a_notification_does() {
    let mut stage = stage();
    let asked = sessiond(&stage, |line| match line {
        "eject HOLIDAY" => "ok HOLIDAY can be pulled out.\n",
        _ => "no Terminal still uses CAMERA.\n",
    });
    open(&mut stage);
    for name in ["HOLIDAY", "CAMERA"] {
        stage.app.click(Role::Button, &format!("Eject {name}"));
        stage.app.settle();
        assert_eq!(stage.open(), 3, "{name}: the taskbar and the list");
        stage.app.window(2);
    }
    assert_eq!(lines(&asked), ["eject HOLIDAY", "eject CAMERA"]);
}

#[test]
fn an_eject_that_never_reached_the_disk_is_refused_in_a_notice() {
    let mut stage = stage();
    sessiond(&stage, |_| "no there is no such volume to pull out\n");
    open(&mut stage);
    stage.app.click(Role::Button, "Eject HOLIDAY");
    assert_eq!(stage.open(), 4);
    stage.app.window(3);
    stage.app.expect(Role::Label, "there is no such volume to pull out");
}

#[test]
fn the_list_goes_with_the_last_volume() {
    let mut stage = stage();
    open(&mut stage);
    volumes(&mut stage, &[("CAMERA", Kind::Card)]);
    assert_eq!(stage.open(), 3);
    stage.app.window(2);
    stage.app.expect_none(Role::Button, "Eject HOLIDAY");
    stage.app.expect(Role::Button, "Eject CAMERA");
    volumes(&mut stage, &[]);
    assert_eq!(stage.open(), 2);
}

#[test]
fn a_volume_s_name_deceives_nobody_and_is_pulled_out_as_it_is() {
    let mut stage = stage();
    let asked = sessiond(&stage, |_| "ok It can be pulled out.\n");
    open(&mut stage);
    volumes(&mut stage, &[("TRIP\u{202e}GPJ", Kind::Usb)]);
    stage.app.window(2);
    stage.app.click(Role::Button, "Eject TRIP\u{25a1}GPJ");
    stage.app.settle();
    assert_eq!(lines(&asked), ["eject TRIP\u{202e}GPJ"]);
}

#[test]
fn a_banner_is_over_the_open_list_and_in_the_corner_without_it() {
    let mut stage = stage();
    came(&mut stage, note(1, "backup", "Backup done", ""));
    let area = |stage: &mut Stage, window| {
        stage.app.window(window);
        stage.app.settle();
        stage.app.panel_area()
    };
    let corner = area(&mut stage, 2);
    stage.app.window(0);
    stage.app.click(Role::PopupButton, "Sticks and cards");
    let list = area(&mut stage, 3);
    let over = area(&mut stage, 2);
    assert_eq!((over.size, over.origin.x), (corner.size, corner.origin.x));
    assert_eq!(list.top() - over.bottom(), 8.0);
    stage.app.window(3);
    assert!(stage.app.dismiss_panel());
    assert_eq!(area(&mut stage, 2), corner);
}

#[test]
fn a_volume_opens_in_atlas() {
    let mut stage = stage();
    open(&mut stage);
    stage.app.click(Role::Button, "Open CAMERA");
    let asked = stage.asked();
    let [.., ShellRequest::Launch { launcher, task, folder, .. }] = &asked[..] else {
        panic!("{asked:?}")
    };
    assert_eq!((launcher.as_str(), task.as_deref()), ("atlas", Some("here")));
    assert_eq!(folder.as_deref(), Some(Path::new("/volumes/CAMERA")));
}
