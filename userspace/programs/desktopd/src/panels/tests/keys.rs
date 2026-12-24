// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keys that the window server takes and sends to the taskbar.

use super::*;

/// Whether the element of `role` named `name` has the keyboard.
fn has_focus(stage: &mut Stage, role: Role, name: &str) -> bool {
    stage.app.find(role, name).has_focus()
}

#[test]
fn the_menu_key_opens_the_super_menu_and_closes_it() {
    let mut stage = Stage::new(&[]);
    stage.key(ShellKeyKind::Menu, 0);
    assert_eq!(stage.open(), 3);
    stage.key(ShellKeyKind::Menu, 0);
    assert_eq!(stage.open(), 2);
}

#[test]
fn search_in_the_super_buttons_menu_opens_the_menu_to_type_in() {
    let mut stage = Stage::new(&[]);
    stage.app.right_click(Role::PopupButton, "Super menu");
    stage.app.click(Role::MenuItem, "Search");
    stage.app.window(2);
    stage.app.type_text("term");
    assert_eq!(stage.app.find(Role::SearchField, "Search").value(), "term");
}

#[test]
fn all_apps_in_the_super_buttons_menu_opens_them() {
    let mut stage = Stage::new(&[]);
    stage.app.right_click(Role::PopupButton, "Super menu");
    stage.app.click(Role::MenuItem, "All apps");
    stage.app.window(2);
    stage.app.expect(Role::Button, "Apps under T");
}

#[test]
fn the_super_buttons_menu_key_puts_the_keyboard_in_its_menu() {
    let mut stage = Stage::new(&[]);
    stage.key(ShellKeyKind::OrbMenu, 0);
    assert!(has_focus(&mut stage, Role::MenuItem, "All apps"));
}

#[test]
fn a_right_press_opens_a_menu_after_the_super_buttons_was_closed_by_keys() {
    let mut stage = Stage::new(&["terminal"]);
    stage.key(ShellKeyKind::OrbMenu, 0);
    stage.app.press("Up Up Right");
    assert!(has_focus(&mut stage, Role::MenuItem, "Lock"));
    stage.app.press("Escape Escape Escape");
    for (role, name, item) in [
        (Role::PopupButton, "Super menu", "All apps"),
        (Role::Button, "Terminal", "App details"),
        (Role::PopupButton, "Super menu", "All apps"),
    ] {
        stage.app.right_click(role, name);
        stage.app.expect(Role::MenuItem, item);
        stage.app.press("Escape Escape");
    }
}

#[test]
fn the_taskbar_key_goes_to_the_first_button() {
    let mut stage = Stage::new(&["terminal", "web"]);
    stage.key(ShellKeyKind::Taskbar, 0);
    assert!(has_focus(&mut stage, Role::Button, "Terminal"));
}

#[test]
fn the_area_key_goes_to_the_notification_area() {
    let mut stage = Stage::new(&["terminal"]);
    stage.key(ShellKeyKind::Area, 0);
    assert!(has_focus(&mut stage, Role::Button, "Connected by cable, 192.168.1.20"));
}

#[test]
fn an_apps_number_presses_its_button() {
    let mut stage = Stage::new(&["terminal", "web", "notes", "mail"]);
    stage.windows(vec![
        window(1, "web"),
        with(window(2, "notes"), state::ACTIVE),
        with(window(3, "mail"), state::ACTIVE),
        window(4, "mail"),
    ]);
    stage.asked();
    stage.key(ShellKeyKind::App, 1);
    assert_eq!(stage.launched(), [launch("terminal")]);
    stage.key(ShellKeyKind::App, 2);
    assert!(matches!(stage.asked()[..], [ShellRequest::Activate(1)]));
    stage.key(ShellKeyKind::App, 3);
    assert!(matches!(stage.asked()[..], [ShellRequest::Minimize(2)]));
    stage.key(ShellKeyKind::App, 4);
    assert!(stage.asked().is_empty(), "several windows show their previews");
    stage.app.window(2);
    stage.app.expect(Role::List, "Windows");
    stage.key(ShellKeyKind::NewWindow, 2);
    assert_eq!(stage.launched(), [launch("web")]);
}

#[test]
fn the_key_of_the_files_opens_another_window_of_atlas_each_time() {
    let mut stage = Stage::new(&["terminal"]);
    stage.windows(vec![with(window(1, "atlas"), state::ACTIVE)]);
    stage.asked();
    stage.key(ShellKeyKind::Files, 0);
    stage.key(ShellKeyKind::Files, 0);
    assert_eq!(stage.launched(), [launch("atlas"), launch("atlas")]);
}

#[test]
fn the_leave_key_asks_before_shutting_down() {
    let mut stage = Stage::new(&[]);
    stage.key(ShellKeyKind::Leave, 0);
    stage.app.window(2);
    stage.app.expect(Role::Heading, "Shut down this computer?");
}
