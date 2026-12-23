// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The taskbar as its settings have it: its edge, its size, its titles, how
//! clear it is, whether it hides, and how the person changes that on it.

use dukui::clipboard::ClipboardData;
use dukui::shell::{PanelPlace, Screen, Size as Points, edge};
use serde_json::json;

use super::*;

/// A desktop with three pins, some windows, and `bar` as the settings of
/// the taskbar.
fn stage(bar: &str) -> Stage {
    let comma = if bar.is_empty() { "" } else { ", " };
    let pins = r#""pinned": ["terminal", "web", "notes"]"#;
    let mut stage = Stage::with(&format!(r#"{{"taskbar": {{{pins}{comma}{bar}}}}}"#));
    stage.windows(vec![
        window(1, "web"),
        with(window(2, "web"), state::ACTIVE),
        window(4, "photos"),
    ]);
    stage.app.settle();
    stage
}

/// Where the taskbar lies.
fn place(stage: &mut Stage) -> PanelPlace {
    stage.app.settle();
    stage.app.panel().0
}

/// Has the settings file say `bar` of the taskbar, as Settings writes it.
fn write(stage: &mut Stage, bar: &str) {
    let file = stage.home.join(settings_file::desktop::PERSONAL);
    fs::write(file, format!(r#"{{"taskbar": {{{bar}}}}}"#)).unwrap();
    // The first look hears of it, and the next takes it once it is quiet.
    for _ in 0..200 {
        stage.app.run(DeskCommand::Settings);
        std::thread::sleep(Duration::from_millis(5));
    }
    stage.app.settle();
}

#[test]
fn everything_on_the_taskbar_follows_its_size() {
    for size in [28, 40, 56] {
        let name = format!("taskbar-bottom-{size}");
        stage(&format!(r#""size": {size}"#)).app.snapshot(&name);
    }
}

#[test]
fn the_taskbar_is_a_column_at_a_side_and_wide_with_titles() {
    stage(r#""edge": "left""#).app.snapshot("taskbar-left");
    stage(r#""edge": "left", "labels": "always""#).app.snapshot("taskbar-left-titles");
    stage(r#""edge": "top""#).app.snapshot("taskbar-top");
}

#[test]
fn windows_have_buttons_with_their_titles() {
    let mut stage = stage(r#""labels": "when-room""#);
    stage.app.snapshot("taskbar-titles");
    stage.asked();
    stage.app.click(Role::Button, "web 1, Web");
    assert!(matches!(stage.asked()[..], [ShellRequest::Activate(1)]));
    stage.app.click(Role::Button, "web 2, Web");
    assert!(matches!(stage.asked()[..], [ShellRequest::Minimize(2)]));
}

#[test]
fn an_app_has_one_button_again_without_the_room_for_all_titles() {
    let mut stage = stage(r#""labels": "when-room""#);
    let size = Points { width: 700, height: 800 };
    stage.app.set_screens(vec![Screen { size, ..screen(1) }]);
    stage.app.expect(Role::Button, "Web, 2 windows");
}

#[test]
fn the_taskbar_is_as_clear_as_the_person_has_it() {
    for clear in [0, 60, 100] {
        let name = format!("taskbar-clear-{clear}");
        stage(&format!(r#""transparency": {clear}"#)).app.snapshot(&name);
    }
}

#[test]
fn the_window_server_blurs_less_as_the_taskbar_clears() {
    let blur = |clear: u32| stage(&format!(r#""transparency": {clear}"#)).app.panel().1.blur;
    assert_eq!([0, 25, 60, 75, 90, 100].map(blur), [0, 1000, 1000, 1000, 400, 0]);
}

#[test]
fn words_are_dark_on_a_clear_taskbar_over_a_white_picture() {
    let settings = r##"{"taskbar": {"pinned": ["terminal"], "transparency": 100},
        "wallpaper": {"picture": "#ffffff"}}"##;
    let mut stage = Stage::with(settings);
    stage.app.settle();
    stage.app.snapshot("taskbar-over-white");
}

#[test]
fn the_taskbar_lies_along_its_edge_and_the_windows_leave_it_free() {
    let all = edge::LEFT | edge::RIGHT | edge::TOP | edge::BOTTOM;
    for (word, without, size) in [
        ("bottom", edge::TOP, (0, 40)),
        ("top", edge::BOTTOM, (0, 40)),
        ("left", edge::RIGHT, (62, 0)),
        ("right", edge::LEFT, (62, 0)),
    ] {
        let place = place(&mut stage(&format!(r#""edge": "{word}""#)));
        let expected =
            PanelPlace { size, edges: all & !without, margin: [0; 4], reserve: size.0 + size.1 };
        assert_eq!(place, expected, "{word}");
    }
}

#[test]
fn the_super_menu_stands_beside_the_taskbar_at_every_edge() {
    let (width, height) = (1280.0, 800.0);
    for (word, beside) in [
        ("bottom", [None, None, Some(height - 42.0), Some(2.0)]),
        ("top", [Some(42.0), None, None, Some(2.0)]),
        ("left", [Some(2.0), None, None, Some(64.0)]),
        ("right", [Some(2.0), Some(width - 64.0), None, None]),
    ] {
        let mut stage = stage(&format!(r#""edge": "{word}""#));
        stage.menu();
        let menu = stage.app.panel_area();
        let sides = [menu.top(), menu.right(), menu.bottom(), menu.left()];
        for (side, expected) in sides.into_iter().zip(beside) {
            assert!(expected.is_none_or(|expected| expected == side), "{word}: {menu:?}");
        }
    }
}

#[test]
fn what_opens_beside_a_hidden_taskbar_leaves_it_room() {
    let mut stage = stage(r#""hide": true"#);
    assert_eq!((place(&mut stage).reserve, stage.app.panel().1.hides), (0, true));
    stage.menu();
    assert_eq!(stage.app.panel().0.margin, [0, 0, 42, 2]);
}

#[test]
fn an_app_that_wants_the_person_brings_a_hidden_taskbar_back() {
    let mut stage = stage(r#""hide": true"#);
    stage.windows(vec![with(window(1, "web"), state::ATTENTION)]);
    assert_eq!((place(&mut stage).reserve, stage.app.panel().1.hides), (0, false));
}

#[test]
fn a_locked_taskbar_is_not_dragged() {
    let mut stage = stage("");
    let before = stage.settings();
    stage.app.drag_by((700.0, 1.0), Vector::new(0.0, -16.0));
    stage.app.drag_by((700.0, 20.0), Vector::new(-600.0, -400.0));
    assert_eq!((stage.settings(), place(&mut stage).size), (before, (0, 40)));
}

#[test]
fn the_inner_edge_of_an_unlocked_taskbar_sets_its_size() {
    let mut stage = stage(r#""locked": false"#);
    stage.app.drag_by((700.0, 1.0), Vector::new(0.0, -15.0));
    assert_eq!(stage.settings()["taskbar"]["size"], json!(54));
    assert_eq!(place(&mut stage).size, (0, 54));
}

#[test]
fn an_unlocked_taskbar_is_dragged_to_another_edge_by_an_empty_part() {
    let mut stage = stage(r#""locked": false"#);
    // A press that slips is none.
    stage.app.drag_by((700.0, 20.0), Vector::new(-3.0, -3.0));
    assert!(stage.settings()["taskbar"]["edge"].is_null());
    stage.app.drag_by((700.0, 20.0), Vector::new(-690.0, -400.0));
    assert_eq!(stage.settings()["taskbar"]["edge"], json!("left"));
    assert_eq!(place(&mut stage).size, (62, 0));
    assert_eq!(stage.open(), 1, "its outline is gone");
}

#[test]
fn the_windows_make_room_once_the_size_has_rested() {
    let mut stage = stage("");
    write(&mut stage, r#""size": 56"#);
    let (size, reserve) = (place(&mut stage).size, place(&mut stage).reserve);
    assert_eq!((size, reserve), ((0, 56), 40));
    stage.app.advance(Duration::from_millis(290));
    assert_eq!(place(&mut stage).reserve, 40);
    stage.app.advance(Duration::from_millis(20));
    assert_eq!(place(&mut stage).reserve, 56);
    // Another edge is another place, which waits for nothing.
    write(&mut stage, r#""size": 56, "edge": "top""#);
    assert_eq!(place(&mut stage).reserve, 56);
}

#[test]
fn an_empty_parts_menu_unlocks_the_taskbar_and_hides_it() {
    // A mark has no menu of its own.
    let empty = "Connected by cable, 192.168.1.20";
    let mut stage = stage("");
    stage.app.right_click(Role::Image, empty);
    stage.app.expect(Role::MenuItem, "Taskbar settings");
    stage.app.click(Role::CheckMenuItem, "Lock the taskbar");
    stage.app.right_click(Role::Image, empty);
    stage.app.click(Role::CheckMenuItem, "Hide it until I need it");
    let bar = &stage.settings()["taskbar"];
    assert_eq!((&bar["locked"], &bar["hide"]), (&json!(false), &json!(true)));
    assert!(stage.app.panel().1.hides);
}

#[test]
fn the_clocks_menu_shows_the_seconds_and_copies_the_time() {
    let clock = "12:00, Saturday, December 12, 2026";
    let mut stage = stage("");
    stage.app.right_click(Role::Image, clock);
    stage.app.click(Role::MenuItem, "Copy the date and time");
    assert_eq!(stage.app.clipboard(), Some(ClipboardData::text(clock)));
    stage.app.right_click(Role::Image, clock);
    stage.app.click(Role::CheckMenuItem, "Show seconds");
    assert_eq!(stage.settings()["taskbar"]["seconds"], json!(true));
    stage.app.advance(Duration::from_secs(3));
    stage.app.expect(Role::Image, "12:00:03, Saturday, December 12, 2026");
}

#[test]
fn a_taskbar_has_the_windows_of_every_screen_where_the_person_wants_that() {
    for (windows, there) in [("this-screen", false), ("every", true)] {
        let mut stage = stage(&format!(r#""windows": "{windows}""#));
        two_screens(&mut stage);
        stage.windows(vec![ShellWindow { screen: Some(ScreenId(2)), ..window(9, "music") }]);
        if there {
            stage.app.expect(Role::Button, "Music, 1 window");
        } else {
            stage.app.expect_none(Role::Button, "Music, 1 window");
        }
    }
}

#[test]
fn the_battery_says_its_percent_and_the_clock_no_date_where_the_person_wants_that() {
    stage(r#""battery_percent": true, "date": false"#).app.snapshot("taskbar-percent");
}

/// Two screens, of which the first is the larger one.
fn two_screens(stage: &mut Stage) {
    let small = Screen { size: Points { width: 1000, height: 700 }, ..screen(2) };
    stage.app.set_screens(vec![screen(1), small]);
    stage.app.settle();
}

#[test]
fn a_taskbar_on_the_main_screen_alone_has_every_window_and_the_others_keys() {
    let mut stage = stage(r#""screens": "main""#);
    two_screens(&mut stage);
    let elsewhere = ShellWindow { screen: Some(ScreenId(2)), ..window(9, "music") };
    stage.windows(vec![elsewhere]);
    stage.app.expect(Role::Button, "Music, 1 window");
    stage.app.window(1);
    let second = stage.app.panel().0;
    assert_eq!((second.size, second.reserve), ((1, 1), 0));
    let key = |kind| ShellEvent::Key(ShellKey { kind, number: 0, screen: ScreenId(2) });
    stage.app.window(0);
    stage.app.tell_shell(key(ShellKeyKind::Area));
    assert!(stage.app.find(Role::Image, "Connected by cable, 192.168.1.20").has_focus());
    // The Super menu opens where the person is, in the corner.
    stage.app.tell_shell(key(ShellKeyKind::Menu));
    assert_eq!(stage.open(), 3);
    stage.app.window(2);
    assert_eq!(stage.app.panel().0.margin, [0, 0, 2, 2]);
}
