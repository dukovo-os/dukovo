// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The taskbar: its pictures, its pointer and what the reader hears of it.

use super::*;

/// A desktop with three pins and apps in every state a button has.
fn running() -> Stage {
    let mut stage = Stage::new(&["terminal", "web", "notes"]);
    stage.windows(vec![
        window(1, "web"),
        window(2, "web"),
        with(window(3, "web"), state::ACTIVE),
        window(4, "photos"),
        with(window(5, "music"), state::ATTENTION),
    ]);
    stage
}

#[test]
fn the_taskbar_shows_the_pins_then_what_runs() {
    pictures("taskbar", running, |_| {});
}

#[test]
fn the_reader_says_which_apps_are_open_active_and_want_attention() {
    let mut stage = running();
    stage.app.expect(Role::PopupButton, "Super menu");
    stage.app.expect(Role::Button, "Terminal");
    assert!(stage.app.find(Role::Button, "Web, 3 windows").is_selected());
    assert!(!stage.app.find(Role::Button, "Photos, 1 window").is_selected());
    stage.app.expect(Role::Button, "Music, 1 window, wants your attention");
    stage.app.expect(Role::Button, "Show the desktop");
}

#[test]
fn the_reader_names_the_notification_area_and_the_clock() {
    let mut stage = Stage::new(&[]);
    stage.app.expect(Role::Button, "Connected by cable, 192.168.1.20");
    stage.app.expect(Role::Button, "Volume 60%");
    stage.app.expect(Role::Button, "On battery, 82%, about 4 h left");
    stage.app.expect(Role::PopupButton, "12:00, Saturday, December 12, 2026");
}

#[test]
fn a_press_starts_shows_or_minimizes_the_app() {
    let mut stage = Stage::new(&["terminal", "web", "notes"]);
    stage.windows(vec![with(window(1, "web"), state::ACTIVE), window(2, "notes")]);
    stage.asked();
    stage.app.click(Role::Button, "Terminal");
    assert_eq!(stage.launched(), [launch("terminal")]);
    stage.app.click(Role::Button, "Web, 1 window");
    assert!(matches!(stage.asked()[..], [ShellRequest::Minimize(1)]));
    stage.app.click(Role::Button, "Notes, 1 window");
    assert!(matches!(stage.asked()[..], [ShellRequest::Activate(2)]));
}

#[test]
fn a_double_press_on_a_pin_starts_the_app_once() {
    let mut stage = Stage::new(&["terminal"]);
    stage.asked();
    stage.app.double_click(Role::Button, "Terminal");
    assert_eq!(stage.launched(), [launch("terminal")]);
}

#[test]
fn a_program_that_tells_no_name_has_a_button_and_a_name_for_the_reader() {
    let mut stage = Stage::new(&[]);
    let nameless = ShellWindow { launcher: None, program: String::new(), ..window(1, "") };
    stage.windows(vec![nameless]);
    stage.app.expect(Role::Button, "Program, 1 window");
}

#[test]
fn shift_and_the_middle_button_start_another_and_ctrl_shift_an_administrators() {
    let mut stage = Stage::new(&["terminal"]);
    stage.windows(vec![with(window(1, "terminal"), state::ACTIVE)]);
    stage.asked();
    let button = "Terminal, 1 window";
    stage.app.click_with(Role::Button, button, Modifiers::SHIFT);
    assert_eq!(stage.launched(), [launch("terminal")]);
    stage.app.middle_click(Role::Button, button);
    assert_eq!(stage.launched(), [launch("terminal")]);
    stage.app.click_with(Role::Button, button, Modifiers::CTRL | Modifiers::SHIFT);
    assert_eq!(stage.launched(), [("terminal".to_owned(), How::Administrator)]);
}

#[test]
fn the_strip_at_the_end_asks_for_the_desktop() {
    let mut stage = Stage::new(&[]);
    stage.asked();
    stage.app.click(Role::Button, "Show the desktop");
    assert!(matches!(stage.asked()[..], [ShellRequest::Clear]));
}

#[test]
fn a_drag_orders_the_pins_and_is_kept() {
    let mut stage = Stage::new(&["terminal", "web", "notes"]);
    stage.app.drag((Role::Button, "Notes"), (Role::Button, "Terminal"));
    let pins = &stage.settings()["taskbar"]["pinned"];
    assert_eq!(*pins, serde_json::json!(["notes", "terminal", "web"]));
}

#[test]
fn a_drag_pins_an_app_that_runs() {
    let mut stage = Stage::new(&["terminal", "web"]);
    stage.windows(vec![window(1, "photos")]);
    stage.app.drag((Role::Button, "Photos, 1 window"), (Role::Button, "Web"));
    let pins = &stage.settings()["taskbar"]["pinned"];
    assert_eq!(*pins, serde_json::json!(["terminal", "photos", "web"]));
}

#[test]
fn buttons_without_room_go_behind_one_for_more() {
    let apps: Vec<&str> = APPS.iter().map(|(id, _, _)| *id).collect();
    let mut stage = Stage::new(&apps);
    stage.app.expect_none(Role::PopupButton, "More apps");
    let narrow =
        dukui::shell::Screen { size: dukui::shell::Size { width: 480, height: 800 }, ..screen(1) };
    stage.app.set_screens(vec![narrow]);
    stage.app.expect(Role::Button, "Calculator");
    stage.app.expect_none(Role::Button, "Web");
    stage.app.click(Role::PopupButton, "More apps");
    stage.app.expect(Role::MenuItem, "Web");
}

#[test]
fn the_super_buttons_menu_has_what_an_administrator_needs() {
    let mut stage = Stage::new(&["terminal"]);
    stage.app.set_screen(0, 760, 1280, 760);
    stage.app.right_click(Role::PopupButton, "Super menu");
    stage.app.settle();
    stage.app.snapshot("menu-super-button");
}

#[test]
fn an_apps_button_has_its_menu() {
    pictures(
        "menu-app",
        || Stage::new(&["terminal"]),
        |stage| {
            stage.app.set_screen(0, 760, 1280, 760);
            stage.app.right_click(Role::Button, "Terminal");
        },
    );
}

/// How often the taskbar looked at the desktop so far.
fn looks(stage: &mut Stage) -> usize {
    stage.app.settle();
    let is_look = |command: &&&str| **command == "taskbar.look";
    stage.app.chains().iter().flat_map(|chain| &chain.commands).filter(is_look).count()
}

#[test]
fn a_battery_and_a_network_that_are_as_they_were_are_no_news() {
    let mut stage = Stage::new(&["web"]);
    // What waits at the start of a session is over by then.
    stage.app.advance(Duration::from_mins(3));
    let before = looks(&mut stage);
    stage.app.run(DeskCommand::Machine(machine()));
    stage.app.advance(Duration::from_mins(3));
    assert_eq!(looks(&mut stage), before);
    let mut emptier = machine();
    emptier.battery.as_mut().unwrap().charge.percent = 40;
    stage.app.run(DeskCommand::Machine(emptier));
    assert!(looks(&mut stage) > before);
}
