// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person's apps added to the menus, on the page of what the person
//! added themselves.

use std::os::fd::AsFd;
use std::sync::mpsc;

use sysapi::net::send_with_fds;

use super::*;

const MAPS: &str = "org.example.browser/app-maps";

/// The web app that a browser added, which a list by ID has first, and the
/// browser.
fn both() -> [Launcher; 2] {
    let browser = Launcher {
        id: "org.example.browser/main".into(),
        name: "Browser".into(),
        listed: true,
        ..Launcher::default()
    };
    let maps = Launcher {
        id: MAPS.into(),
        name: "Maps".into(),
        icon: "maps.svg".into(),
        added: true,
        ..browser.clone()
    };
    [maps, browser]
}

/// bundled in `folder`, which lists [`both`] until the web app is removed,
/// which it answers with `removes`. The requests to remove one come out of
/// the receiver.
fn bundled(folder: &Folder, removes: &'static str) -> mpsc::Receiver<String> {
    let socket = UnixListener::bind(folder.files().bundled).unwrap();
    let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dukui/dukui-render/icons/notes.svg");
    let (heard, asked) = mpsc::channel();
    thread::spawn(move || {
        let mut is_there = true;
        for stream in socket.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            if line.starts_with("launcher-icon\t") {
                let icon = fs::File::open(&icon).unwrap();
                send_with_fds(&stream, b"ok an icon\n", &[icon.as_fd()]).unwrap();
            } else if line.starts_with("launcher-remove\t") {
                is_there &= !removes.starts_with("ok");
                stream.write_all(removes.as_bytes()).unwrap();
                heard.send(line).unwrap();
            } else {
                stream.write_all(&launchers::write(&both()[usize::from(!is_there)..])).unwrap();
            }
        }
    });
    asked
}

/// The page with the web app, and what bundled is asked to remove, which it
/// answers with `removes`.
fn stage(removes: &'static str) -> (Stage, mpsc::Receiver<String>) {
    let folder = Folder::with("", "");
    let asked = bundled(&folder, removes);
    let mut stage = Stage::opened(folder);
    stage.go("Added by you");
    stage.app.settle();
    (stage, asked)
}

#[test]
fn what_an_app_added_stands_under_the_persons_own_with_the_app_it_is_of() {
    let mut stage = stage("ok removed\n").0;
    stage.app.expect(Role::Heading, "Added by your apps");
    stage.app.expect(Role::Label, "Added by Browser");
    stage.app.expect_none(Role::Button, "Remove... Browser");
    stage.app.snapshot("added-by-apps");
}

#[test]
fn an_installed_app_is_called_as_it_is_and_not_as_what_it_added() {
    let mut stage = stage("ok removed\n").0;
    stage.go("Installed apps");
    stage.app.expect(Role::Link, "Browser");
    stage.app.expect_none(Role::Link, "Maps");
}

#[test]
fn removing_it_asks_once_and_takes_the_list_away_with_the_last() {
    let (mut stage, asked) = stage("ok removed\n");
    stage.app.click(Role::Button, "Remove... Maps");
    stage.app.expect(Role::Heading, "Remove Maps?");
    stage.app.snapshot("added-by-apps-remove");
    stage.app.click(Role::Button, "Remove it");
    stage.app.settle();
    let line = asked.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(line, format!("launcher-remove\t{MAPS}\n"));
    assert!(stage.said().contains(&"Maps was removed".to_owned()));
    stage.app.expect_none(Role::Heading, "Added by your apps");
}

#[test]
fn one_that_was_not_removed_says_why_and_stays() {
    let mut stage = stage("error the disk is full\n").0;
    stage.app.click(Role::Button, "Remove... Maps");
    stage.app.click(Role::Button, "Remove it");
    stage.app.settle();
    stage.app.expect(Role::Label, "It was not removed: the disk is full");
    stage.app.click(Role::Button, "Cancel");
    stage.app.expect(Role::Button, "Remove... Maps");
}
