// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The icons of the notification area that the person hid, behind their
//! arrow.

use dukui::shell::edge;

use super::*;

const NETWORK: &str = "Connected by cable, 192.168.1.20";
const VOLUME: &str = "Volume 60%";
const ARROW: &str = "Hidden icons";

/// A desktop whose taskbar has `bar` as its settings.
fn stage(bar: &str) -> Stage {
    let mut stage = Stage::with(&format!(r#"{{"taskbar": {{{bar}}}}}"#));
    stage.app.settle();
    stage
}

fn two_hidden() -> Stage {
    stage(r#""hidden_icons": ["volume", "battery", "notifications"]"#)
}

#[test]
fn a_hidden_icon_stands_behind_the_arrow_and_shows_over_it() {
    let mut stage = two_hidden();
    stage.app.expect(Role::Image, NETWORK);
    stage.app.expect_none(Role::Image, VOLUME);
    stage.app.expect(Role::Image, "12:00, Saturday, December 12, 2026");
    stage.app.click(Role::PopupButton, ARROW);
    assert_eq!(stage.open(), 2);
    stage.app.window(1);
    stage.app.expect(Role::Image, VOLUME);
    stage.app.expect(Role::Image, "On battery, 82%, about 4 h left");
    stage.app.expect_none(Role::Image, NETWORK);
    // It stands over the arrow, 2 points from the bar.
    let (place, area) = (stage.app.panel().0, stage.app.panel_area());
    assert_eq!((place.edges, place.margin[2]), (edge::BOTTOM | edge::RIGHT, 2));
    stage.app.window(0);
    stage.app.click(Role::PopupButton, ARROW);
    assert_eq!(stage.open(), 1, "the same arrow closes it");
    // The arrow is under the panel's middle.
    stage.app.advance(Duration::from_millis(200));
    stage.app.drag_by((area.center().x, 20.0), Vector::new(0.0, 0.0));
    assert_eq!(stage.open(), 2, "{area:?}");
}

#[test]
fn the_press_on_the_arrow_that_the_window_server_closed_it_by_opens_nothing() {
    let mut stage = two_hidden();
    stage.app.click(Role::PopupButton, ARROW);
    assert_eq!(stage.open(), 2);
    stage.app.window(1);
    assert!(stage.app.dismiss_panel());
    assert_eq!(stage.open(), 1);
    stage.app.window(0);
    stage.app.click(Role::PopupButton, ARROW);
    assert_eq!(stage.open(), 1);
    stage.app.advance(Duration::from_millis(200));
    stage.app.click(Role::PopupButton, ARROW);
    assert_eq!(stage.open(), 2);
}

#[test]
fn there_is_no_arrow_when_nothing_that_the_machine_has_is_hidden() {
    for bar in ["", r#""hidden_icons": ["notifications"]"#] {
        stage(bar).app.expect_none(Role::PopupButton, ARROW);
    }
    let settings = r#"{"taskbar": {"hidden_icons": ["network"]}}"#;
    let wireless = Machine { network: None, ..machine() };
    let mut stage = Stage::on(wireless, Stage::person(), settings, |_| {});
    stage.app.settle();
    stage.app.expect_none(Role::PopupButton, ARROW);
}

#[test]
fn the_line_of_an_empty_part_opens_the_taskbars_page() {
    let mut stage = stage("");
    stage.asked();
    stage.app.right_click(Role::Image, NETWORK);
    stage.app.click(Role::MenuItem, "Choose which icons show...");
    stage.app.settle();
    let asked = stage.asked();
    let [ShellRequest::Launch { launcher, task, .. }] = asked.as_slice() else {
        panic!("{asked:?}")
    };
    assert_eq!((launcher.as_str(), task.as_deref()), ("settings", Some("taskbar")));
}

#[test]
fn a_hidden_icon_has_the_menu_that_brings_it_back_by_the_mouse_and_the_menu_key() {
    for by_key in [false, true] {
        let mut stage = two_hidden();
        stage.app.click(Role::PopupButton, ARROW);
        assert_eq!(stage.open(), 2);
        stage.app.window(1);
        stage.asked();
        if by_key {
            // The first icon has the keyboard as the panel opens.
            stage.app.press("Shift+F10");
        } else {
            stage.app.right_click(Role::Image, VOLUME);
        }
        stage.app.click(Role::MenuItem, "Choose which icons show...");
        assert_eq!(stage.open(), 1, "the panel closes, by_key: {by_key}");
        let asked = stage.asked();
        let [ShellRequest::Launch { launcher, task, .. }] = asked.as_slice() else {
            panic!("{asked:?}")
        };
        assert_eq!((launcher.as_str(), task.as_deref()), ("settings", Some("taskbar")));
    }
}

#[test]
fn the_arrow_and_its_icons_are_drawn_at_the_bottom_and_at_a_side() {
    for (name, bar) in [
        ("tray", r#""hidden_icons": ["volume", "battery"]"#),
        ("tray-left", r#""hidden_icons": ["volume", "battery"], "edge": "left""#),
    ] {
        let mut stage = stage(bar);
        stage.app.click(Role::PopupButton, ARROW);
        stage.app.settle();
        stage.app.snapshot(name);
        stage.app.window(1);
        stage.app.settle();
        stage.app.snapshot(&format!("{name}-panel"));
        stage.app.check_accessibility();
    }
}
