// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The icons on the desktop, their menus and the menu of the ground.

use dukui::layout::Vector;
use dukui::shell::{ShellDesktops, ShellKeyKind};
use dukui::testing::KeyboardLayout;
use serde_json::{Value, json};

use super::*;

/// Six apps in two columns, as drawn.
const SIX: &str = r#"{"icons": {"items": [
    {"launcher": "calculator", "at": [0, 0]}, {"launcher": "camera", "at": [0, 1]},
    {"launcher": "mail", "at": [0, 2]}, {"launcher": "music", "at": [1, 0]},
    {"launcher": "terminal", "at": [1, 1]}, {"launcher": "notes", "at": [1, 2]}]}}"#;

/// The desktop's window, after the taskbar's.
const DESKTOP: usize = 1;

/// The middle of the cell at `column` and `row` of a grid of 48 points.
fn cell(column: f64, row: f64) -> (f64, f64) {
    (16.0 + 90.0 * column + 38.0, 16.0 + 84.0 * row + 42.0)
}

/// A desktop with `settings`, on its own window.
fn shown(settings: &str) -> Stage {
    let mut stage = Stage::with(settings);
    stage.app.settle();
    stage.app.window(DESKTOP);
    stage
}

fn icons(stage: &mut Stage) -> Value {
    stage.settings()["icons"].clone()
}

fn launchers(stage: &mut Stage) -> Vec<String> {
    let items = icons(stage)["items"].clone();
    let items = items.as_array().unwrap().iter();
    items.map(|item| item["launcher"].as_str().unwrap().to_owned()).collect()
}

fn selected(stage: &mut Stage, name: &str) -> bool {
    stage.app.find(Role::ListItem, name).is_selected()
}

fn focused(stage: &mut Stage, name: &str) -> bool {
    stage.app.find(Role::ListItem, name).has_focus()
}

/// Has the keyboard on the desktop, as Super+D does.
fn keyboard(stage: &mut Stage) {
    stage.key(ShellKeyKind::Desk, 0);
    stage.app.settle();
}

/// Presses the line `name` of the submenu `under` of the ground's menu.
fn ground(stage: &mut Stage, under: &str, role: Role, name: &str) {
    stage.app.right_click(Role::List, "Desktop");
    stage.app.click(Role::MenuItem, under);
    stage.app.click(role, name);
    stage.app.settle();
}

#[test]
fn the_reader_hears_a_list_of_icons_that_are_chosen_or_not() {
    let mut stage = shown(SIX);
    stage.app.expect(Role::List, "Desktop");
    assert!(!selected(&mut stage, "Calculator"));
    stage.app.click(Role::ListItem, "Calculator");
    assert!(selected(&mut stage, "Calculator"));
    assert!(!selected(&mut stage, "Camera"));
}

#[test]
fn the_desktop_is_as_drawn() {
    pictures(
        "desktop-icons",
        || shown(SIX),
        |stage| {
            stage.app.click(Role::ListItem, "Terminal");
        },
    );
}

#[test]
fn what_is_chosen_shows_fainter_while_the_person_works_in_a_window() {
    let named = SIX.replace(r#""mail", "#, r#""mail", "name": "Letters From Home", "#);
    for look in [LOOKS[0], LOOKS[2]] {
        let mut stage = shown(&named);
        stage.look(look);
        stage.app.click(Role::ListItem, "Letters From Home");
        stage.windows(vec![with(window(1, "terminal"), state::ACTIVE)]);
        stage.app.settle();
        let (scheme, text_size, direction) = look;
        let variant = Variants::one(scheme, text_size, direction);
        stage.app.snapshot_in("desktop-in-a-window", variant);
    }
}

#[test]
fn a_press_chooses_with_ctrl_and_shift_and_on_the_ground_nothing() {
    let mut stage = shown(SIX);
    stage.app.click(Role::ListItem, "Calculator");
    stage.app.click_with(Role::ListItem, "Mail", Modifiers::CTRL);
    assert!(selected(&mut stage, "Calculator") && selected(&mut stage, "Mail"));
    assert!(!selected(&mut stage, "Camera"));
    stage.app.click_with(Role::ListItem, "Music", Modifiers::SHIFT);
    assert!(selected(&mut stage, "Mail") && selected(&mut stage, "Music"));
    stage.app.press_at((600.0, 400.0));
    stage.app.release_at((600.0, 400.0));
    stage.app.settle();
    assert!(!selected(&mut stage, "Mail") && !selected(&mut stage, "Music"));
}

#[test]
fn two_presses_open_an_app_and_one_press_does_with_one_press() {
    let mut stage = shown(SIX);
    stage.app.click(Role::ListItem, "Mail");
    stage.app.settle();
    assert!(stage.launched().is_empty());
    stage.app.double_click(Role::ListItem, "Camera");
    stage.app.settle();
    assert_eq!(stage.launched(), [launch("camera")]);
    drop(stage);
    let mut stage = shown(r#"{"icons": {"items": ["mail"], "one_press": true}}"#);
    stage.app.click(Role::ListItem, "Mail");
    stage.app.settle();
    assert_eq!(stage.launched(), [launch("mail")]);
}

#[test]
fn a_drag_from_the_ground_draws_a_frame_that_chooses_what_it_touches() {
    pictures(
        "desktop-frame",
        || shown(SIX),
        |stage| {
            stage.app.press_at((500.0, 60.0));
            stage.app.drag_to((120.0, 300.0));
        },
    );
    let mut stage = shown(SIX);
    stage.app.press_at((250.0, 30.0));
    stage.app.drag_to((60.0, 150.0));
    stage.app.release_at((60.0, 150.0));
    stage.app.settle();
    for (name, chosen) in [
        ("Calculator", true),
        ("Camera", true),
        ("Music", true),
        ("Terminal", true),
        ("Mail", false),
    ] {
        assert_eq!(selected(&mut stage, name), chosen, "{name}");
    }
}

#[test]
fn a_dragged_icon_stands_where_it_is_dropped_and_the_file_has_it() {
    let mut stage = shown(SIX);
    stage.app.drag_by(cell(1.0, 2.0), Vector::new(180.0, 0.0));
    let items = icons(&mut stage)["items"].clone();
    let notes = items.as_array().unwrap().iter().find(|i| i["launcher"] == "notes").unwrap();
    assert_eq!(notes["at"], json!([3, 2]));
}

#[test]
fn the_chosen_icons_move_together() {
    let mut stage = shown(SIX);
    stage.app.click(Role::ListItem, "Calculator");
    stage.app.click_with(Role::ListItem, "Camera", Modifiers::CTRL);
    stage.app.drag_by(cell(0.0, 1.0), Vector::new(270.0, 0.0));
    let items = icons(&mut stage)["items"].clone();
    let at = |id: &str| {
        items.as_array().unwrap().iter().find(|i| i["launcher"] == id).unwrap()["at"].clone()
    };
    assert_eq!((at("calculator"), at("camera")), (json!([3, 0]), json!([3, 1])));
}

#[test]
fn super_d_gives_the_desktop_the_keyboard_and_the_keys_go_by_the_grid() {
    let mut stage = shown(SIX);
    keyboard(&mut stage);
    assert!(focused(&mut stage, "Calculator") && selected(&mut stage, "Calculator"));
    stage.app.press("Down");
    assert!(focused(&mut stage, "Camera") && selected(&mut stage, "Camera"));
    stage.app.press("Right");
    assert!(focused(&mut stage, "Terminal"));
    stage.app.press("Home");
    assert!(focused(&mut stage, "Calculator"));
    stage.app.press("End");
    assert!(focused(&mut stage, "Notes"));
    stage.app.type_text("mai");
    assert!(focused(&mut stage, "Mail"));
    stage.app.press("Ctrl+A");
    assert!(selected(&mut stage, "Camera") && selected(&mut stage, "Notes"));
    stage.app.press("Space");
    assert!(!selected(&mut stage, "Mail"));
    stage.app.press("Home");
    stage.app.press("Enter");
    stage.app.settle();
    assert_eq!(stage.launched(), [launch("calculator")]);
}

#[test]
fn super_d_twice_leaves_no_icon_chosen() {
    let mut stage = shown(SIX);
    let working = |stage: &mut Stage, state| {
        stage.windows(vec![with(window(1, "terminal"), state)]);
        stage.app.settle();
    };
    working(&mut stage, state::ACTIVE);
    keyboard(&mut stage);
    working(&mut stage, state::MINIMIZED);
    assert!(selected(&mut stage, "Calculator"));
    working(&mut stage, state::ACTIVE);
    assert!(!selected(&mut stage, "Calculator"));
    // What the person chose stays.
    stage.app.click(Role::ListItem, "Camera");
    working(&mut stage, state::MINIMIZED);
    working(&mut stage, state::ACTIVE);
    assert!(selected(&mut stage, "Camera"));
}

#[test]
fn the_arrows_to_the_sides_are_mirrored_where_reading_starts_at_the_right() {
    let mut stage = Stage::with(SIX);
    stage.look((Scheme::Dark, 100, Direction::RightToLeft));
    stage.app.settle();
    stage.app.window(DESKTOP);
    keyboard(&mut stage);
    stage.app.press("Left");
    assert!(focused(&mut stage, "Music"));
}

#[test]
fn a_name_is_typed_in_place_and_escape_leaves_it_and_empty_gives_the_apps_back() {
    let mut stage = shown(SIX);
    keyboard(&mut stage);
    stage.app.press("F2");
    stage.app.settle();
    stage.app.type_text("Sums");
    stage.app.press("Enter");
    stage.app.settle();
    stage.app.expect(Role::ListItem, "Sums");
    assert_eq!(icons(&mut stage)["items"][0]["name"], "Sums");
    stage.app.press("F2");
    stage.app.settle();
    stage.app.type_text("Other");
    stage.app.press("Escape");
    stage.app.settle();
    stage.app.expect(Role::ListItem, "Sums");
    stage.app.press("F2");
    stage.app.settle();
    stage.app.press("Delete");
    stage.app.press("Enter");
    stage.app.settle();
    stage.app.expect(Role::ListItem, "Calculator");
    assert_eq!(icons(&mut stage)["items"][0].get("name"), None);
}

#[test]
fn renaming_is_drawn_in_place_of_the_name() {
    let mut stage = shown(SIX);
    keyboard(&mut stage);
    stage.app.press("F2");
    stage.app.settle();
    stage.app.snapshot("desktop-rename");
}

#[test]
fn delete_takes_the_chosen_off_and_undo_puts_them_back_for_ten_seconds() {
    let mut stage = shown(SIX);
    stage.app.click(Role::ListItem, "Calculator");
    stage.app.click_with(Role::ListItem, "Music", Modifiers::CTRL);
    stage.app.press("Delete");
    stage.app.settle();
    stage.app.expect_none(Role::ListItem, "Calculator");
    assert_eq!(launchers(&mut stage), ["camera", "mail", "terminal", "notes"]);
    stage.app.snapshot("desktop-removed");
    let said = "Removed from the desktop. Press Ctrl+Z to undo.".to_owned();
    assert!(stage.heard().contains(&said));
    stage.app.click(Role::Button, "Undo");
    stage.app.settle();
    assert_eq!(
        launchers(&mut stage),
        ["calculator", "camera", "mail", "music", "terminal", "notes"]
    );
    stage.app.expect_none(Role::Button, "Undo");
    stage.app.click(Role::ListItem, "Camera");
    stage.app.press("Delete");
    stage.app.settle();
    stage.app.advance(Duration::from_secs(9));
    stage.app.expect(Role::Button, "Undo");
    stage.app.advance(Duration::from_secs(2));
    stage.app.expect_none(Role::Button, "Undo");
}

#[test]
fn the_others_stay_where_they_are_when_an_icon_goes_unless_they_arrange_themselves() {
    for arrange in [false, true] {
        let mut stage = shown(SIX);
        if arrange {
            ground(&mut stage, "View", Role::CheckMenuItem, "Arrange by itself");
        }
        let place = |stage: &mut Stage, name| stage.app.find(Role::ListItem, name).place();
        let (camera, mail) = (place(&mut stage, "Camera"), place(&mut stage, "Mail"));
        stage.app.click(Role::ListItem, "Camera");
        stage.app.press("Delete");
        stage.app.settle();
        let left = if arrange { camera } else { mail };
        assert_eq!(place(&mut stage, "Mail"), left, "arranged by itself: {arrange}");
        stage.app.click(Role::Button, "Undo");
        stage.app.settle();
        assert_eq!((place(&mut stage, "Camera"), place(&mut stage, "Mail")), (camera, mail));
    }
}

#[test]
fn an_icons_menu_opens_at_it_and_chooses_it() {
    let mut stage = shown(SIX);
    stage.app.click(Role::ListItem, "Calculator");
    stage.app.right_click(Role::ListItem, "Terminal");
    stage.app.settle();
    assert!(selected(&mut stage, "Terminal") && !selected(&mut stage, "Calculator"));
    stage.app.snapshot("desktop-menu-icon");
    stage.app.click(Role::MenuItem, "Remove from the desktop");
    stage.app.settle();
    assert!(!launchers(&mut stage).contains(&"terminal".to_owned()));
}

#[test]
fn view_sets_the_size_the_grid_the_order_by_itself_and_whether_icons_show() {
    let mut stage = shown(SIX);
    stage.app.right_click(Role::List, "Desktop");
    stage.app.click(Role::MenuItem, "View");
    stage.app.settle();
    assert!(stage.app.find(Role::RadioMenuItem, "Medium icons").is_checked());
    stage.app.settle();
    stage.app.snapshot("desktop-menu-view");
    stage.app.press("Escape");
    stage.app.press("Escape");
    ground(&mut stage, "View", Role::RadioMenuItem, "Large icons");
    assert_eq!(icons(&mut stage)["size"], 64);
    ground(&mut stage, "View", Role::CheckMenuItem, "Line up on a grid");
    assert_eq!(icons(&mut stage)["grid"], false);
    ground(&mut stage, "View", Role::CheckMenuItem, "Arrange by itself");
    assert_eq!(icons(&mut stage)["arrange"], true);
    ground(&mut stage, "View", Role::CheckMenuItem, "Show icons on the desktop");
    assert_eq!(icons(&mut stage)["show"], false);
    stage.app.expect_none(Role::ListItem, "Calculator");
    // The ground still has its menu.
    ground(&mut stage, "View", Role::CheckMenuItem, "Show icons on the desktop");
    stage.app.expect(Role::ListItem, "Calculator");
}

#[test]
fn sort_by_orders_once_by_name_or_by_kind() {
    let mut stage = shown(SIX);
    ground(&mut stage, "Sort by", Role::MenuItem, "Name");
    assert_eq!(
        launchers(&mut stage),
        ["calculator", "camera", "mail", "music", "notes", "terminal"]
    );
    assert_eq!(icons(&mut stage)["sort"], "name");
    ground(&mut stage, "Sort by", Role::MenuItem, "Kind");
    assert_eq!(icons(&mut stage)["sort"], "kind");
}

#[test]
fn open_in_terminal_starts_it() {
    let mut stage = shown(SIX);
    stage.app.right_click(Role::List, "Desktop");
    stage.app.click(Role::MenuItem, "Open in Terminal");
    stage.app.settle();
    assert_eq!(stage.launched(), [launch("terminal")]);
}

#[test]
fn icons_show_on_the_main_screen_or_on_every_one() {
    for screens in ["main", "all"] {
        let settings = format!(r#"{{"icons": {{"items": ["mail"], "screens": {screens:?}}}}}"#);
        let mut stage = shown(&settings);
        stage.app.set_screens(vec![screen(1), screen(2)]);
        stage.app.settle();
        // Each screen has its taskbar and its desktop, the first of which
        // is the main one's.
        stage.app.window(1);
        stage.app.expect(Role::ListItem, "Mail");
        stage.app.window(3);
        if screens == "all" {
            stage.app.expect(Role::ListItem, "Mail");
        } else {
            stage.app.expect_none(Role::ListItem, "Mail");
        }
    }
}

#[test]
fn what_stands_on_a_bright_picture_has_a_shade_behind_its_name() {
    let bright = |home: &Path| {
        crate::first_time::shown(home).unwrap();
        let picture = home.join("white.svg");
        let white = r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="10"><rect width="16" height="10" fill="#e8eef8"/></svg>"##;
        fs::write(&picture, white).unwrap();
        let mut settings: Value = serde_json::from_str(SIX).unwrap();
        settings["wallpaper"] = json!({ "picture": picture });
        let personal = home.join(settings_file::desktop::PERSONAL);
        fs::write(personal, settings.to_string()).unwrap();
    };
    let mut stage = Stage::made(SIX, bright);
    stage.app.settle();
    stage.app.window(DESKTOP);
    stage.app.snapshot("desktop-bright");
}

/// Opens the dialog from the ground's menu, and goes to its window.
fn adding(stage: &mut Stage) {
    ground(stage, "New", Role::MenuItem, "App or program...");
    stage.app.window(2);
    stage.app.settle();
}

#[test]
fn app_or_program_opens_a_dialog_that_adds_the_app_that_is_typed() {
    let mut stage = shown(SIX);
    adding(&mut stage);
    stage.app.expect(Role::ListItem, "Calculator, on the desktop");
    stage.app.expect(Role::ListItem, "Paint");
    stage.app.snapshot("desktop-add");
    stage.app.type_text("pai");
    stage.app.expect_none(Role::ListItem, "Store");
    stage.app.press("Enter");
    assert_eq!(stage.open(), 2);
    assert_eq!(launchers(&mut stage).last().unwrap(), "paint");
}

#[test]
fn escape_closes_the_dialog_with_nothing_added() {
    let mut stage = shown(SIX);
    let before = launchers(&mut stage);
    adding(&mut stage);
    stage.app.type_text("pai");
    stage.app.press("Escape");
    assert_eq!(stage.open(), 2);
    assert_eq!(launchers(&mut stage), before);
}

#[test]
fn an_app_on_the_desktop_is_not_added_twice_and_two_presses_add_one() {
    let mut stage = shown(SIX);
    adding(&mut stage);
    stage.app.type_text("calc");
    stage.app.press("Enter");
    assert_eq!(stage.open(), 3, "the dialog stays");
    stage.app.press("Escape");
    assert_eq!(stage.open(), 2, "Escape closes it still");
    stage.app.window(DESKTOP);
    adding(&mut stage);
    stage.app.double_click(Role::ListItem, "Help");
    assert_eq!(stage.open(), 2);
    assert_eq!(launchers(&mut stage).iter().filter(|id| *id == "help").count(), 1);
}

#[test]
fn an_app_of_the_super_menu_is_added_and_removed_from_its_menu() {
    let mut stage = Stage::with(SIX);
    stage.menu();
    stage.app.click(Role::Button, "All apps");
    stage.app.right_click(Role::ListItem, "Paint");
    stage.app.click(Role::MenuItem, "Add to the desktop");
    stage.app.settle();
    assert_eq!(launchers(&mut stage).last().unwrap(), "paint");
    // The menu closed with the line that was chosen.
    stage.menu();
    stage.app.click(Role::Button, "All apps");
    stage.app.right_click(Role::ListItem, "Paint");
    stage.app.click(Role::MenuItem, "Remove from the desktop");
    stage.app.settle();
    assert!(!launchers(&mut stage).contains(&"paint".to_owned()));
}

#[test]
fn an_app_dragged_from_the_super_menu_is_put_where_it_is_dropped() {
    let mut stage = Stage::with(SIX);
    stage.menu();
    stage.app.click(Role::Button, "All apps");
    stage.app.drag_to_window((Role::ListItem, "Paint"), DESKTOP, (Role::List, "Desktop"));
    let items = icons(&mut stage)["items"].clone();
    let paint = items.as_array().unwrap().iter().find(|i| i["launcher"] == "paint").unwrap();
    // The middle of the desktop.
    assert_eq!(paint["at"], json!([7, 4]));
}

#[test]
fn an_icon_dragged_onto_the_taskbar_is_pinned() {
    let mut stage =
        shown(r#"{"taskbar": {"pinned": ["calculator"]}, "icons": {"items": ["mail"]}}"#);
    stage.app.drag_to_window((Role::ListItem, "Mail"), 0, (Role::Button, "Calculator"));
    let pinned = stage.settings()["taskbar"]["pinned"].clone();
    assert!(pinned.as_array().unwrap().contains(&json!("mail")), "{pinned}");
    stage.app.window(DESKTOP);
    stage.app.expect(Role::ListItem, "Mail");
}

#[test]
fn an_icon_that_no_app_has_shows_nothing_and_stays_in_the_file() {
    let mut stage = shown(r#"{"icons": {"items": ["gone", "mail"]}}"#);
    stage.app.expect(Role::ListItem, "Mail");
    ground(&mut stage, "Sort by", Role::MenuItem, "Name");
    assert_eq!(launchers(&mut stage), ["mail", "gone"]);
}

#[test]
fn the_keys_open_the_details_and_the_menu_of_an_icon() {
    let mut stage = shown(SIX);
    keyboard(&mut stage);
    stage.app.press("Shift+F10");
    stage.app.settle();
    stage.app.expect(Role::MenuItem, "Remove from the desktop");
    stage.app.press("Escape");
    stage.app.press("Alt+Enter");
    assert_eq!(stage.open(), 3, "the Super menu shows the app's details");
    stage.app.window(2);
    stage.app.expect(Role::Button, "Back");
}

/// What a person does to the desktop in one sitting leaves the file as
/// desktop.json(5) describes it.
#[test]
fn a_session_of_these_commands_leaves_the_file_as_its_man_page_says() {
    let mut stage = shown(r#"{"icons": {"items": ["terminal", "mail"]}}"#);
    ground(&mut stage, "View", Role::RadioMenuItem, "Large icons");
    ground(&mut stage, "Sort by", Role::MenuItem, "Name");
    keyboard(&mut stage);
    stage.app.press("Home");
    stage.app.press("F2");
    stage.app.settle();
    stage.app.type_text("Post");
    stage.app.press("Enter");
    stage.app.settle();
    adding(&mut stage);
    stage.app.type_text("paint");
    stage.app.press("Enter");
    stage.app.settle();
    stage.app.window(DESKTOP);
    ground(&mut stage, "View", Role::CheckMenuItem, "Arrange by itself");
    ground(&mut stage, "View", Role::CheckMenuItem, "Line up on a grid");
    let expected = json!({
        "items": [
            {"launcher": "mail", "name": "Post"},
            {"launcher": "terminal"},
            {"launcher": "paint"}
        ],
        "size": 64,
        "sort": "name",
        "arrange": true,
        "grid": false
    });
    assert_eq!(icons(&mut stage), expected);
}

fn place(stage: &mut Stage, name: &str) -> [i32; 4] {
    stage.app.find(Role::ListItem, name).place().unwrap()
}

#[test]
fn a_held_delete_or_enter_acts_once_and_a_held_arrow_goes_on() {
    let mut stage = shown(SIX);
    keyboard(&mut stage);
    stage.app.hold("Down", 1);
    assert!(focused(&mut stage, "Mail"));
    stage.app.hold("Enter", 3);
    stage.app.settle();
    assert_eq!(stage.launched(), [launch("mail")]);
    stage.app.hold("Delete", 3);
    stage.app.settle();
    assert_eq!(launchers(&mut stage), ["calculator", "camera", "music", "terminal", "notes"]);
}

#[test]
fn the_keys_of_a_screen_without_icons_reach_the_desktop_that_has_them() {
    let mut stage = shown(SIX);
    stage.app.set_screens(vec![screen(1), screen(2)]);
    stage.app.settle();
    let (kind, phase) = (ShellKeyKind::Desk, ShellKeyPhase::Pressed);
    let key = ShellKey { kind, phase, number: 0, screen: ScreenId(2) };
    stage.app.tell_shell(ShellEvent::Key(key));
    stage.app.settle();
    stage.app.window(DESKTOP);
    assert!(focused(&mut stage, "Calculator") && selected(&mut stage, "Calculator"));
}

#[test]
fn shift_and_the_reader_count_the_icons_as_the_grid_shows_them() {
    let mut stage = shown(
        r#"{"icons": {"items": [{"launcher": "mail", "at": [0, 2]},
            {"launcher": "notes", "at": [1, 0]}, {"launcher": "calculator", "at": [0, 0]},
            {"launcher": "camera", "at": [0, 1]}]}}"#,
    );
    assert_eq!(stage.app.find(Role::ListItem, "Calculator").position(), Some((1, 4)));
    assert_eq!(stage.app.find(Role::ListItem, "Mail").position(), Some((3, 4)));
    keyboard(&mut stage);
    stage.app.press("Shift+Down");
    stage.app.press("Shift+Down");
    for (name, chosen) in [("Calculator", true), ("Camera", true), ("Mail", true), ("Notes", false)]
    {
        assert_eq!(selected(&mut stage, name), chosen, "{name}");
    }
}

#[test]
fn ctrl_takes_the_keyboard_on_without_the_choice_and_adds_with_space() {
    let mut stage = shown(SIX);
    keyboard(&mut stage);
    stage.app.press("Ctrl+Down");
    assert!(focused(&mut stage, "Camera") && !selected(&mut stage, "Camera"));
    assert!(selected(&mut stage, "Calculator"));
    stage.app.press("Ctrl+Space");
    assert!(selected(&mut stage, "Camera") && selected(&mut stage, "Calculator"));
    stage.app.press("Ctrl+Space");
    assert!(!selected(&mut stage, "Camera"));
}

#[test]
fn alt_and_arrows_move_an_icon_and_the_file_has_it_once_the_keys_rest() {
    let mut stage = shown(SIX);
    keyboard(&mut stage);
    let (before, below) = (place(&mut stage, "Calculator"), place(&mut stage, "Music"));
    stage.app.press("Alt+Right");
    stage.app.press("Alt+Right");
    assert_ne!(place(&mut stage, "Calculator"), before);
    assert_ne!(place(&mut stage, "Calculator"), below, "past the column that is taken");
    assert!(focused(&mut stage, "Calculator"));
    assert_eq!(icons(&mut stage)["items"][0]["at"], json!([0, 0]), "not while keys are pressed");
    stage.app.advance(Duration::from_secs(1));
    stage.app.settle();
    assert_eq!(icons(&mut stage)["items"][0]["at"], json!([3, 0]));
}

#[test]
fn another_key_writes_a_move_that_still_waits() {
    let mut stage = shown(SIX);
    keyboard(&mut stage);
    stage.app.press("Alt+Right");
    stage.app.press("Down");
    stage.app.settle();
    assert_eq!(icons(&mut stage)["items"][0]["at"], json!([2, 0]));
}

#[test]
fn ctrl_z_brings_back_what_was_removed_and_the_removal_says_so() {
    let mut stage = shown(SIX);
    keyboard(&mut stage);
    stage.app.press("Delete");
    stage.app.settle();
    let said = "Removed from the desktop. Press Ctrl+Z to undo.".to_owned();
    assert!(stage.heard().contains(&said));
    stage.app.press("Ctrl+Z");
    stage.app.settle();
    assert_eq!(launchers(&mut stage).len(), 6);
}

#[test]
fn a_list_the_administrator_fixed_takes_no_delete_name_or_move() {
    let system = |home: &Path| {
        crate::first_time::shown(home).unwrap();
        let mut settings: Value = serde_json::from_str(SIX).unwrap();
        settings["fixed"] = json!(["icons.items"]);
        fs::write(home.join("system.json"), settings.to_string()).unwrap();
    };
    let mut stage = Stage::made(SIX, system);
    stage.app.settle();
    stage.app.window(DESKTOP);
    keyboard(&mut stage);
    let before = place(&mut stage, "Calculator");
    for key in ["Delete", "F2", "Alt+Right"] {
        stage.app.press(key);
        stage.app.settle();
    }
    assert_eq!(place(&mut stage, "Calculator"), before);
    stage.app.expect_none(Role::Button, "Undo");
    stage.app.expect_none(Role::TextField, "Name");
    assert!(!stage.heard().iter().any(|said| said.starts_with("Removed")));
}

#[test]
fn a_desktop_read_from_the_right_has_its_first_column_at_the_right() {
    let mut stage = Stage::with(SIX);
    stage.look((Scheme::Dark, 100, Direction::RightToLeft));
    stage.app.settle();
    stage.app.window(DESKTOP);
    assert!(place(&mut stage, "Calculator")[0] > place(&mut stage, "Music")[0]);
}

#[test]
fn the_arrows_of_the_add_dialog_say_the_line_and_bring_it_into_sight() {
    let mut stage = shown(SIX);
    adding(&mut stage);
    stage.app.expect(Role::List, "All apps");
    stage.heard();
    let mut last = Vec::new();
    for _ in 0..40 {
        stage.app.press("Down");
        stage.app.settle();
        let said = stage.heard();
        if !said.is_empty() {
            last = said;
        }
    }
    let name = last.pop().unwrap();
    let chosen = stage.app.find(Role::ListItem, &name);
    assert!(chosen.is_selected(), "{name}");
    let [_, top, _, height] = chosen.place().unwrap();
    let below = stage.app.find(Role::Button, "Cancel").place().unwrap()[1];
    assert!(top + height <= below, "{name} at {top} is under the list, above {below}");
}

/// Has the screen's row hold the desktops `row`.
fn row(stage: &mut Stage, row: &[u32]) {
    let desktops = ShellDesktops {
        screen: ScreenId(1),
        row: row.to_vec(),
        shown: 0,
        arranged: false,
        layouts: Vec::new(),
    };
    let list = ShellList { desktops: vec![desktops], ..ShellList::default() };
    stage.app.tell_shell(ShellEvent::Windows(Arc::new(list)));
    stage.app.settle();
}

/// What the window server was asked to call the desktops since the last
/// call.
fn names(stage: &mut Stage) -> Vec<String> {
    let asked = stage.asked().into_iter();
    let names = asked.filter_map(|request| match request {
        ShellRequest::NameDesktop(_, at, name) => Some(format!("{at}={name}")),
        _ => None,
    });
    names.collect()
}

const WORK: &str = r#"{"desktops": {"DP-1": [{"name": "Work"}]}}"#;

#[test]
fn a_name_written_into_the_file_by_another_is_taken_and_not_written_over() {
    let mut stage = Stage::with(WORK);
    row(&mut stage, &[1, 2]);
    assert_eq!(names(&mut stage), ["0=Work", "1="]);
    let personal = stage.home.join(settings_file::desktop::PERSONAL);
    let edited = r#"{"desktops": {"DP-1": [{"name": "Mail"}, {"name": "Play", "x": 1}]}}"#;
    fs::write(&personal, edited).unwrap();
    // A window's title changes before the file is read again.
    row(&mut stage, &[1, 2]);
    // The file is looked at once it has been quiet for a moment.
    for _ in 0..2 {
        stage.app.run(DeskCommand::Settings);
        stage.app.settle();
        std::thread::sleep(Duration::from_millis(100));
    }
    row(&mut stage, &[1, 2]);
    assert_eq!(names(&mut stage), ["0=Mail", "1=Play"]);
    assert_eq!(fs::read_to_string(&personal).unwrap(), edited);
}

#[test]
fn names_that_cannot_be_written_bring_no_notice() {
    let mut stage = Stage::with(WORK);
    row(&mut stage, &[1, 2]);
    stage.heard();
    let personal = stage.home.join(settings_file::desktop::PERSONAL);
    fs::write(&personal, "{,}").unwrap();
    let open = stage.open();
    row(&mut stage, &[2, 1]);
    assert_eq!(stage.open(), open);
    assert!(!stage.heard().contains(&"That did not work".to_owned()));
    assert_eq!(fs::read_to_string(&personal).unwrap(), "{,}");
}

#[test]
fn the_desktops_shortcuts_go_by_the_letter_of_the_persons_layout() {
    let mut stage = shown(SIX);
    keyboard(&mut stage);
    stage.app.set_layout(KeyboardLayout::French);
    stage.app.press("Ctrl+A");
    assert!(selected(&mut stage, "Camera") && selected(&mut stage, "Notes"));
}

#[test]
fn the_chosen_app_of_the_add_dialog_stays_chosen_when_the_list_moves_under_it() {
    let mut stage = shown(SIX);
    adding(&mut stage);
    stage.app.press("Down");
    stage.app.settle();
    let chosen = stage.app.find(Role::List, "All apps").items();
    let second = chosen[1].clone();
    let early =
        Launcher { id: "a.a/main".into(), name: "Aaa".into(), listed: true, ..Launcher::default() };
    stage.apps(vec![early]);
    stage.app.settle();
    assert!(stage.app.find(Role::ListItem, &second).is_selected(), "{second}");
}

#[test]
fn a_clock_that_is_set_back_holds_no_undo_on_the_screen() {
    let mut stage = shown(SIX);
    stage.app.click(Role::ListItem, "Calculator");
    stage.app.press("Delete");
    stage.app.settle();
    stage.app.expect(Role::Button, "Undo");
    stage.app.set_now("2020-01-01T00:00:00Z".parse().unwrap());
    stage.app.settle();
    stage.app.advance(Duration::from_secs(11));
    stage.app.settle();
    stage.app.expect_none(Role::Button, "Undo");
}
