// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keys that the window server takes and sends to the taskbar.

use super::overview::listed;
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
    stage.app.press("Up Up Up Right");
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

#[test]
fn a_tip_names_the_keys_as_the_person_changed_them_and_none_that_there_are_not() {
    let tip = |changed: &str| {
        let mut stage = windows("{}", changed);
        stage.app.find(Role::Button, "Show the desktop").description()
    };
    assert_eq!(tip("{}"), "Show the desktop, Super+D");
    assert_eq!(tip(r#"{"keys": {"changed": {"clear": "Super+J"}}}"#), "Show the desktop, Super+J");
    // Its words alone are its name already.
    assert_eq!(tip(r#"{"keys": {"changed": {"clear": ""}}}"#), "");
}

#[test]
fn a_menu_shows_the_keys_as_the_person_changed_them_and_none_that_there_are_not() {
    let changed = r#"{"keys": {"changed": {"search": "Super+Shift+E", "clear": ""}}}"#;
    let mut stage = windows("{}", changed);
    stage.app.set_screen(0, 760, 1280, 760);
    stage.app.right_click(Role::PopupButton, "Super menu");
    stage.app.settle();
    stage.app.snapshot("menu-changed-keys");
}

#[test]
fn a_tip_names_the_keys_as_the_person_changed_them() {
    for (keys, name) in [
        ("{}", "Desktop 1, Super+Tab"),
        (r#"{"overview": "Super+Shift+E"}"#, "Desktop 1, Super+Shift+E"),
        (r#"{"overview": ""}"#, "Desktop 1"),
    ] {
        let mut stage = windows("{}", &format!(r#"{{"keys": {{"changed": {keys}}}}}"#));
        listed(&mut stage, Vec::new(), 2, 0);
        stage.app.expect(Role::Button, name);
    }
}

/// A desktop whose window server's settings are `person`, over the system's
/// `system`.
fn windows(system: &str, person: &str) -> Stage {
    Stage::made(r#"{"taskbar": {"pinned": ["terminal"]}}"#, |home| {
        crate::first_time::shown(home).unwrap();
        fs::write(home.join("windowd.json"), system).unwrap();
        let own = home.join(settings_file::windows::PERSONAL);
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(own, person).unwrap();
    })
}

#[test]
fn a_key_of_the_person_s_own_starts_what_stands_at_its_place() {
    let own = r#"{"keys": {"own": [
        {"keys": "Super+J", "launcher": "notes"},
        {"keys": "Super+F8", "launcher": 3},
        {"keys": "Super+F9", "launcher": "web", "task": "private"}]}}"#;
    let mut stage = windows("{}", own);
    stage.asked();
    stage.key(ShellKeyKind::Own, 1);
    assert_eq!(stage.launched(), [launch("notes")]);
    stage.key(ShellKeyKind::Own, 3);
    let asked = stage.asked();
    let [ShellRequest::Launch { launcher, task, .. }] = &asked[..] else { panic!("{asked:?}") };
    assert_eq!((launcher.as_str(), task.as_deref()), ("web", Some("private")));
    for place in [-1, 0, 2, 4, i32::MAX] {
        stage.key(ShellKeyKind::Own, place);
        assert_eq!(stage.launched(), [], "{place}");
    }
}

#[test]
fn a_theme_that_the_system_fixes_is_not_changed_and_the_person_is_told() {
    let mut stage = windows(r#"{"fixed": ["look"]}"#, "{}");
    stage.app.run(DeskCommand::DarkTheme);
    let system = stage.home.join("windowd.json").display().to_string();
    stage.app.window(2);
    let why = format!("look.theme is set for everyone in {system} and cannot be changed.");
    stage.app.expect(Role::Label, &why);
    let own = fs::read_to_string(stage.home.join(settings_file::windows::PERSONAL)).unwrap();
    assert_eq!(own, "{}");
}
