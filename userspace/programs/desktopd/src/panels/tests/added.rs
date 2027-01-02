// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A launcher that an app added to the menus, as a browser does for a web
//! app that the person installed there (ADR 1408): what is known of it, and
//! how it is removed without the app that added it.

use std::sync::mpsc;
use std::time::Duration;

use super::*;

const BROWSER: &str = "org.example.browser/main";
const MAPS: &str = "org.example.browser/maps";

/// The browser and the web app that it added.
fn both() -> Vec<Launcher> {
    let browser = Launcher {
        id: BROWSER.into(),
        name: "Browser".into(),
        icon: "browser.svg".into(),
        publisher: "Example".into(),
        version: "4.2".into(),
        listed: true,
        ..Launcher::default()
    };
    let maps = Launcher {
        id: MAPS.into(),
        name: "Maps".into(),
        icon: "maps.png".into(),
        version: String::new(),
        added: true,
        ..browser.clone()
    };
    vec![browser, maps]
}

/// A desktop with both on the taskbar, in the Super menu and on the desktop,
/// a window of each, and bundled.
fn stage() -> (Stage, mpsc::Receiver<String>) {
    let pins = json!([BROWSER, MAPS]);
    let icons = json!([{"launcher": BROWSER, "at": [0, 0]}, {"launcher": MAPS, "at": [0, 1]}]);
    let settings = json!({
        "taskbar": {"pinned": pins}, "super_menu": {"pinned": pins}, "icons": {"items": icons},
    });
    let mut stage = Stage::with(&settings.to_string());
    let asked = super::developed::bundled(&stage.home, None);
    stage.windows(vec![window(1, BROWSER), window(2, MAPS)]);
    stage.apps(both());
    stage.app.settle();
    (stage, asked)
}

/// What of the two is in each place.
fn places(stage: &mut Stage) -> [String; 3] {
    let settings = stage.settings();
    [&settings["taskbar"]["pinned"], &settings["super_menu"]["pinned"], &settings["icons"]["items"]]
        .map(ToString::to_string)
}

#[test]
fn its_details_say_which_app_added_it_and_nothing_else_of_that_app() {
    let mut stage = stage().0;
    stage.menu();
    stage.app.type_text("maps");
    stage.app.click(Role::Button, "App details");
    stage.app.settle();
    stage.app.expect(Role::Label, "Added by");
    stage.app.expect_none(Role::Label, "Version");
    stage.app.expect_none(Role::Label, "Size");
    stage.app.snapshot("added-details");
}

#[test]
fn removing_it_closes_and_removes_it_alone() {
    let (mut stage, asked) = stage();
    stage.menu();
    stage.app.type_text("maps");
    stage.app.settle();
    stage.app.right_click(Role::ListItem, "Maps, App");
    stage.app.click(Role::MenuItem, "Remove it...");
    assert_eq!(stage.open(), 3);
    stage.app.window(2);
    stage.app.settle();
    stage.app.expect(Role::Heading, "Remove Maps?");
    stage.app.snapshot("added-remove");
    stage.asked();
    stage.app.click(Role::Button, "Remove it");
    assert!(matches!(stage.asked()[..], [ShellRequest::Close(2)]), "the browser stays open");
    stage.windows(vec![window(1, BROWSER)]);
    let line = asked.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(line, "launcher-remove\torg.example.browser/maps\n");
    assert_eq!(stage.open(), 2);
    let said = stage.heard_as_it_closed();
    assert!(said.iter().any(|said| said == "Maps was removed"), "{said:?}");
}

#[test]
fn what_is_gone_while_its_app_is_there_leaves_every_place() {
    let mut stage = stage().0;
    stage.apps(both().into_iter().take(1).collect());
    stage.app.settle();
    for place in places(&mut stage) {
        assert!(place.contains(BROWSER) && !place.contains(MAPS), "{place}");
    }
}

#[test]
fn what_is_gone_with_its_app_keeps_its_places() {
    let mut stage = stage().0;
    stage.apps(Vec::new());
    stage.app.settle();
    for place in places(&mut stage) {
        assert!(place.contains(BROWSER) && place.contains(MAPS), "{place}");
    }
}
