// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop does while an app sees the screen: the mark, the list
//! that it opens, and which panels no app is given.

use dukui::shell::{ShellCapturing, ShellSees};

use super::notes::{came, note};
use super::quick::{center, stage};
use super::*;

/// What the list says that the first app sees.
const ATLAS: &str = "Meeting sees \u{201c}Atlas\u{201d}";

/// The app `name`, which sees `sees`.
fn app(name: &str, sees: ShellSees) -> ShellCapturing {
    let app = format!("org.lantern.{}", name.to_lowercase());
    ShellCapturing { app, name: name.into(), sees }
}

/// Has the apps `ids` see something.
fn seen_by(stage: &mut Stage, ids: &[&str]) {
    let apps =
        [app("Meeting", ShellSees::Window("Atlas".into())), app("Tour", ShellSees::WholeScreen)];
    let apps = apps.into_iter().filter(|app| ids.contains(&&*app.app));
    stage.app.tell_shell(ShellEvent::Captures(apps.collect()));
    stage.app.settle();
}

/// Opens the list of two apps, for the test to go on in it.
fn open(stage: &mut Stage) {
    seen_by(stage, &["org.lantern.meeting", "org.lantern.tour"]);
    stage.app.click(Role::Button, "2 apps see your screen");
    stage.app.settle();
    stage.app.window(2);
}

#[test]
fn the_apps_that_see_the_screen_are_listed_with_stop() {
    pictures("captures", stage, open);
}

#[test]
fn the_list_says_what_each_app_sees_in_words_of_its_own() {
    let mut stage = stage();
    open(&mut stage);
    for (sees, says) in [
        (ShellSees::Window(String::new()), "Meeting sees a window"),
        (ShellSees::Screen(2), "Meeting sees screen 2"),
        (ShellSees::Things(3), "Meeting sees 3 things"),
        // A title ends no isolate but its own.
        (ShellSees::Window("\u{2069}At\u{2067}las".into()), ATLAS),
    ] {
        stage.app.tell_shell(ShellEvent::Captures(vec![app("Meeting", sees)]));
        stage.app.settle();
        stage.app.window(2);
        stage.app.expect(Role::Button, &format!("Stop: {says}"));
    }
}

#[test]
fn stop_in_the_list_asks_the_window_server_to_end_that_app_s() {
    let mut stage = stage();
    open(&mut stage);
    stage.asked();
    stage.app.click(Role::Button, &format!("Stop: {ATLAS}"));
    let asked = stage.asked();
    let [ShellRequest::StopCapture(app)] = &asked[..] else { panic!("{asked:?}") };
    assert_eq!(app, "org.lantern.meeting");
    // The list follows what the window server says, and goes with the last.
    seen_by(&mut stage, &["org.lantern.tour"]);
    stage.app.window(2);
    stage.app.expect_none(Role::Button, &format!("Stop: {ATLAS}"));
    seen_by(&mut stage, &[]);
    assert_eq!(stage.open(), 2);
}

#[test]
fn the_mark_is_there_while_an_app_sees_the_screen_and_the_taskbar_names_none() {
    let mut stage = stage();
    stage.app.expect_none(Role::Button, "An app sees your screen");
    seen_by(&mut stage, &["org.lantern.meeting"]);
    stage.app.expect(Role::Button, "An app sees your screen");
    // Each app that sees the screen sees the taskbar.
    stage.app.hover(Role::Button, "An app sees your screen");
    stage.app.advance(Duration::from_secs(2));
    stage.app.snapshot("captures-mark");
    seen_by(&mut stage, &[]);
    stage.app.expect_none(Role::Button, "An app sees your screen");
}

#[test]
fn no_app_is_given_the_banners_the_center_or_who_shares_and_every_app_the_taskbar() {
    let banners = |stage: &mut Stage| {
        came(stage, note(1, "mail", "Rosa", "Dinner?"));
        stage.app.settle();
        stage.app.window(2);
        stage.app.expect(Role::Button, "Mail: Rosa. Dinner?");
    };
    for show in [&banners as &dyn Fn(&mut Stage), &center, &open] {
        let mut stage = stage();
        assert!(!stage.app.panel_is_unshared(), "the taskbar");
        show(&mut stage);
        assert!(stage.app.panel_is_unshared());
    }
}
