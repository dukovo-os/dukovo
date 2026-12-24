// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the panels leave out for a guest, for who is no administrator and
//! for fixed settings, and what a second screen shows.

use super::*;

/// A desktop of `person`, with the terminal and a bundle's app of their own
/// pinned in the Super menu.
fn seated(person: Person) -> Stage {
    let settings = r#"{"super_menu": {"pinned": ["terminal", "org.example.zed/main"]}}"#;
    let mut stage = Stage::seated(person, settings, |home| {
        crate::first_time::shown(home).unwrap();
    });
    let app = Launcher {
        id: "org.example.zed/main".into(),
        name: "Zed".into(),
        listed: true,
        ..Launcher::default()
    };
    stage.apps(vec![app]);
    stage
}

#[test]
fn a_guest_has_no_line_that_administers_or_uninstalls() {
    let guest = Person { administrator: false, guest: true, ..Stage::person() };
    let mut stage = seated(guest);
    stage.menu();
    stage.app.right_click(Role::ListItem, "Terminal");
    stage.app.expect_none(Role::MenuItem, "Run as administrator");
    stage.app.press("Escape");
    stage.app.right_click(Role::ListItem, "Zed");
    stage.app.expect(Role::MenuItem, "App details");
    stage.app.expect_none(Role::MenuItem, "Uninstall...");
}

#[test]
fn who_is_no_administrator_is_offered_no_administrators_line() {
    let standard = Person { administrator: false, ..Stage::person() };
    let mut stage = seated(standard);
    stage.app.right_click(Role::PopupButton, "Super menu");
    stage.app.expect(Role::MenuItem, "Terminal");
    stage.app.expect_none(Role::MenuItem, "Terminal as administrator");
    stage.app.press("Escape");
    stage.menu();
    stage.app.right_click(Role::ListItem, "Terminal");
    stage.app.expect_none(Role::MenuItem, "Run as administrator");
}

#[test]
fn fixed_pins_have_no_line_that_changes_them() {
    let mut stage = Stage::made("{}", |home| {
        let fixed = r##"{"fixed": ["super_menu.pinned", "taskbar.pinned"],
            "wallpaper": {"picture": "#102a4c"}}"##;
        fs::write(home.join("system.json"), fixed).unwrap();
        crate::first_time::shown(home).unwrap();
    });
    stage.menu();
    stage.app.right_click(Role::ListItem, "Terminal");
    stage.app.expect(Role::MenuItem, "App details");
    for line in ["Pin to the taskbar", "Unpin from the taskbar", "Unpin from Super menu"] {
        stage.app.expect_none(Role::MenuItem, line);
    }
}

#[test]
fn a_second_screen_shows_its_own_windows_and_a_clock_but_no_area() {
    let mut stage = Stage::new(&[]);
    stage.app.set_screens(vec![screen(1), screen(2)]);
    let there = ShellWindow { screen: Some(ScreenId(2)), ..window(1, "web") };
    stage.windows(vec![there, window(2, "notes")]);
    stage.app.window(2);
    stage.app.expect(Role::Button, "Web, 1 window");
    stage.app.expect_none(Role::Button, "Notes, 1 window");
    stage.app.expect(Role::PopupButton, "12:00, Saturday, December 12, 2026");
    stage.app.expect_none(Role::Button, "Volume 60%");
    stage.app.window(0);
    stage.app.expect(Role::Button, "Notes, 1 window");
    stage.app.expect(Role::Button, "Volume 60%");
}
