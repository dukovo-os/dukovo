// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that runs from its developer's folder, beside the installed one
//! of its name: its wrench, its folder, its menu and how it is removed.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixListener;
use std::sync::mpsc;

use launchers::Developed;
use sysapi::net::send_with_fds;

use super::*;

/// The app in the making.
const DEVELOPED: &str = "org.example.notes.dev/main";

/// The installed app and the one in the making, in the person's folder
/// `notes`.
fn notes(home: &Path) -> Vec<Launcher> {
    let installed = Launcher {
        id: "org.example.notes/main".into(),
        name: "Notes".into(),
        icon: "notes.svg".into(),
        listed: true,
        ..Launcher::default()
    };
    let folder = home.join("notes").display().to_string();
    let developed = Developed { folder, build: "0".repeat(64) };
    let developed =
        Launcher { id: DEVELOPED.into(), developed: Some(developed), ..installed.clone() };
    vec![installed, developed]
}

/// A desktop with both apps pinned to the taskbar and an open window of
/// each, and with bundled, which has their icon and measured `data` bytes of
/// the one in the making. The requests but those for icons and facts come
/// out of the receiver.
fn stage(data: Option<u64>) -> (Stage, mpsc::Receiver<String>) {
    let mut stage = Stage::new(&["org.example.notes/main", DEVELOPED]);
    let listener = UnixListener::bind(stage.home.join("bundled")).unwrap();
    let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dukui/dukui-render/icons/notes.svg");
    let (heard, asked) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            if line.starts_with("launcher-icon\t") {
                let icon = fs::File::open(&icon).unwrap();
                send_with_fds(&stream, b"ok an icon\n", &[icon.as_fd()]).unwrap();
            } else if line.starts_with("info\t") {
                let data = data.map(|bytes| format!(r#", "data_size": {{"bytes": {bytes}}}"#));
                let facts = format!(r#"{{"bytes": 9000000{}}}"#, data.unwrap_or_default());
                let answer = format!("document {}\n{facts}ok facts\n", facts.len());
                (&stream).write_all(answer.as_bytes()).unwrap();
            } else {
                (&stream).write_all(b"ok removed\n").unwrap();
                if heard.send(line).is_err() {
                    return;
                }
            }
        }
    });
    let apps = notes(&stage.home);
    stage.windows(vec![window(1, &apps[0].id), window(2, DEVELOPED)]);
    stage.apps(apps);
    stage.app.settle();
    (stage, asked)
}

/// Opens the dialog that removes the app in the making.
fn removing(stage: &mut Stage) {
    stage.app.right_click(Role::Button, "Notes (developing), 1 window");
    stage.app.click(Role::MenuItem, "Remove it...");
    stage.app.window(1);
    stage.app.settle();
}

#[test]
fn a_search_shows_it_with_the_wrench_and_its_folder_beside_the_installed_one() {
    pictures(
        "developed-search",
        || stage(None).0,
        |stage| {
            stage.menu();
            stage.app.type_text("notes d");
            stage.app.press("Backspace Backspace");
        },
    );
}

#[test]
fn the_reader_names_its_folder_in_a_search() {
    let mut stage = stage(None).0;
    stage.menu();
    stage.app.type_text("notes");
    stage.app.settle();
    stage.app.expect(Role::ListItem, "Notes, App");
    stage.app.expect(Role::ListItem, "Notes (developing), ~/notes");
}

#[test]
fn its_button_has_the_wrench_and_a_menu_of_its_own() {
    pictures(
        "developed-menu",
        || stage(None).0,
        |stage| {
            stage.app.set_screen(0, 760, 1280, 760);
            stage.app.right_click(Role::Button, "Notes (developing), 1 window");
        },
    );
}

#[test]
fn it_wears_the_wrench_on_the_plain_programs_icon_too() {
    let mut stage = Stage::new(&[DEVELOPED]);
    let mut apps = notes(&stage.home);
    apps[1].icon = String::new();
    stage.apps(apps);
    stage.app.settle();
    stage.app.snapshot("developed-plain");
}

#[test]
fn removing_it_says_that_its_data_goes_and_its_folder_stays() {
    pictures("developed-remove", || stage(Some(212_000)).0, removing);
}

#[test]
fn removing_it_takes_its_data_and_says_so_without_its_size_too() {
    let (mut stage, asked) = stage(None);
    removing(&mut stage);
    stage.app.expect(Role::Label, "Its own data and your answers to its questions go.");
    stage.asked();
    stage.app.click(Role::Button, "Remove it");
    assert!(matches!(stage.asked()[..], [ShellRequest::Close(2)]), "it is closed first");
    stage.windows(Vec::new());
    let line = asked.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(line, "remove\torg.example.notes.dev\tme\tpurge\n");
    assert_eq!(stage.open(), 1);
    stage.app.window(0);
    assert_eq!(stage.said(), "Notes (developing) was removed");
}
