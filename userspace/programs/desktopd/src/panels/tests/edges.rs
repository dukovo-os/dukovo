// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What opens beside the taskbar and what lies on the desktop, with the
//! taskbar at each edge of the screen, hidden, large and with titles.

use dukui::layout::{Point, Rect, Size, Vector};
use serde_json::json;
use window_protocols::shell::Progress;

use super::notes::{came, note};
use super::quick::laptop;
use super::*;

const EDGES: [&str; 4] = ["bottom", "top", "left", "right"];

/// A screen of 1280 by 800 whose taskbar has `bar` as its settings beside
/// three pins, with three windows of two apps.
fn stage(bar: &str) -> Stage {
    let pins = r#""pinned": ["terminal", "web", "notes"]"#;
    let settings = format!(r#"{{"taskbar": {{{pins}, {bar}}}}}"#);
    let mut stage = Stage::made(&settings, laptop);
    stage.app.set_screens(vec![screen(1)]);
    stage.windows(vec![window(1, "web"), window(2, "web"), window(3, "photos")]);
    stage.app.settle();
    stage
}

/// Where the panel in window `number` lies on the screen.
fn area(stage: &mut Stage, number: usize) -> Rect {
    stage.app.window(number);
    stage.app.settle();
    stage.app.panel_area()
}

/// Where the button `name` of the taskbar lies on the screen.
fn button(stage: &mut Stage, role: Role, name: &str) -> Rect {
    let bar = area(stage, 0);
    let place = stage.app.find(role, name).place().unwrap_or_else(|| panic!("{name}"));
    let [left, top, width, height] = place.map(f64::from);
    let corner = Point::new(bar.left() + left, bar.top() + top);
    Rect::new(corner, Size::new(width, height))
}

/// How far `panel` is from `bar`, which lies at `edge`.
fn from_bar(edge: &str, panel: Rect, bar: Rect) -> f64 {
    match edge {
        "bottom" => bar.top() - panel.bottom(),
        "top" => panel.top() - bar.bottom(),
        "left" => panel.left() - bar.right(),
        _ => bar.left() - panel.right(),
    }
}

/// How far the middles of `one` and `other` are from each other along a
/// taskbar at `edge`.
fn aside(edge: &str, one: Rect, other: Rect) -> f64 {
    let apart = one.center() - other.center();
    if matches!(edge, "left" | "right") { apart.y.abs() } else { apart.x.abs() }
}

/// How far the far end of `panel` is from the end of the screen that the
/// notification area is at.
fn from_end(edge: &str, panel: Rect) -> f64 {
    if matches!(edge, "left" | "right") { 800.0 - panel.bottom() } else { 1280.0 - panel.right() }
}

#[test]
fn previews_open_beside_the_taskbar_and_centered_on_their_button() {
    let bars = [
        (r#""size": 40"#, "Web, 2 windows"),
        (r#""size": 56"#, "Web, 2 windows"),
        (r#""hide": true"#, "Web, 2 windows"),
        // One button for each window, whose previews are of that window.
        (r#""labels": "always""#, "web 2, Web"),
    ];
    for edge in EDGES {
        for (bar, name) in bars {
            let what = format!("{edge}, {bar}");
            let mut stage = stage(&format!(r#""edge": "{edge}", {bar}"#));
            let button = button(&mut stage, Role::Button, name);
            let bar = area(&mut stage, 0);
            stage.app.hover(Role::Button, name);
            stage.app.advance(Duration::from_millis(400));
            assert_eq!(stage.open(), 3, "{what}");
            let previews = area(&mut stage, 2);
            assert_eq!(from_bar(edge, previews, bar), 2.0, "{what}: {previews:?}");
            let free = aside(edge, previews, button);
            // One that has no room to be centered starts 8 points from the
            // end of the taskbar.
            let start =
                if matches!(edge, "left" | "right") { previews.top() } else { previews.left() };
            assert!(free <= 1.0 || start == 8.0, "{what}: {previews:?} over {button:?}");
        }
    }
}

#[test]
fn a_windows_own_button_previews_that_window_alone() {
    let mut stage = stage(r#""labels": "always""#);
    stage.app.hover(Role::Button, "web 2, Web");
    stage.app.advance(Duration::from_millis(400));
    assert_eq!(stage.open(), 3);
    stage.app.window(2);
    stage.app.expect(Role::ListItem, "web 2, Web");
    stage.app.expect_none(Role::ListItem, "web 1, Web");
}

#[test]
fn the_center_and_the_volumes_stand_at_the_corner_of_the_notification_area() {
    for edge in EDGES {
        for bar in [r#""size": 40"#, r#""size": 28"#, r#""hide": true"#] {
            let what = format!("{edge}, {bar}");
            let mut stage = stage(&format!(r#""edge": "{edge}", {bar}"#));
            let bar = area(&mut stage, 0);
            stage.key(ShellKeyKind::Center, 0);
            assert_eq!(stage.open(), 3, "{what}");
            let center = area(&mut stage, 2);
            assert_eq!((from_bar(edge, center, bar), from_end(edge, center)), (2.0, 2.0), "{what}");
            assert!(center.top() >= 2.0 && center.left() >= 2.0, "{what}: {center:?}");
            stage.app.press("Escape");
            stage.app.window(0);
            stage.app.click(Role::PopupButton, "Sticks and cards");
            assert_eq!(stage.open(), 3, "{what}");
            let list = area(&mut stage, 2);
            assert_eq!((from_bar(edge, list, bar), from_end(edge, list)), (2.0, 2.0), "{what}");
        }
    }
}

#[test]
fn banners_stand_at_the_corner_of_the_notification_area() {
    for edge in EDGES {
        for bar in [r#""size": 40"#, r#""hide": true"#] {
            let what = format!("{edge}, {bar}");
            let mut stage = stage(&format!(r#""edge": "{edge}", {bar}"#));
            let bar = area(&mut stage, 0);
            came(&mut stage, note(1, "backup", "Backup done", ""));
            assert_eq!(stage.open(), 3, "{what}");
            let one = area(&mut stage, 2);
            let room = from_bar(edge, one, bar);
            assert_eq!(from_end(edge, one), room, "{what}: {one:?}");
            // The newest is nearest to the corner.
            came(&mut stage, note(2, "mail", "A letter came", ""));
            let two = area(&mut stage, 2);
            assert_eq!((from_bar(edge, two, bar), from_end(edge, two)), (room, room), "{what}");
            let mut high = |name: &str| stage.app.find(Role::Button, name).place().unwrap()[1];
            let newest_above = high("Mail: A letter came") < high("backup: Backup done");
            assert_eq!(newest_above, edge == "top", "{what}");
        }
    }
}

#[test]
fn the_icons_of_the_desktop_keep_clear_of_the_taskbar_at_its_edge() {
    let icons = r#""icons": {"items": [{"launcher": "calculator", "at": [0, 0]}]}"#;
    for (edge, hides, left, top) in [
        ("bottom", false, 0, 0),
        ("top", false, 0, 40),
        ("left", false, 62, 0),
        ("right", false, 0, 0),
        ("left", true, 0, 0),
        ("top", true, 0, 0),
    ] {
        let bar = format!(r#""taskbar": {{"edge": "{edge}", "hide": {hides}}}"#);
        let mut stage = Stage::with(&format!("{{{bar}, {icons}}}"));
        stage.app.set_screens(vec![screen(1)]);
        stage.app.settle();
        let window = area(&mut stage, 1);
        let [x, y, ..] = stage.app.find(Role::ListItem, "Calculator").place().unwrap();
        let at = (window.left() + f64::from(x), window.top() + f64::from(y));
        assert_eq!(at, (f64::from(16 + left), f64::from(16 + top)), "{edge}, hides: {hides}");
        // One that is dropped at the far corner stands in the last cell,
        // clear of the taskbar.
        let free = match edge {
            "right" => (1280.0 - 62.0, 800.0),
            "bottom" => (1280.0, 760.0),
            _ => (1280.0, 800.0),
        };
        let [_, _, width, height] = stage.app.find(Role::ListItem, "Calculator").place().unwrap();
        let from = (f64::from(x + width / 2), f64::from(y + height / 2));
        let to = (free.0 - 10.0 - window.left(), free.1 - 10.0 - window.top());
        stage.app.drag_by(from, Vector::new(to.0 - from.0, to.1 - from.1));
        stage.app.settle();
        let [x, y, ..] = stage.app.find(Role::ListItem, "Calculator").place().unwrap();
        let right = window.left() + f64::from(x + width);
        let bottom = window.top() + f64::from(y + height);
        let cells = free.0 - 106.0..=free.0;
        assert!(cells.contains(&right), "{edge}, hides: {hides}: {right}");
        assert!((free.1 - 100.0..=free.1).contains(&bottom), "{edge}, hides: {hides}: {bottom}");
    }
}

#[test]
fn the_arrows_away_from_a_side_open_the_previews_and_a_drag_that_way_the_menu() {
    for (edge, away, by) in [("left", "Right", 40.0), ("right", "Left", -40.0)] {
        let mut stage = stage(&format!(r#""edge": "{edge}""#));
        stage.key(ShellKeyKind::Taskbar, 0);
        stage.app.press("Tab");
        assert!(stage.app.find(Role::Button, "Web, 2 windows").has_focus());
        stage.app.press(&format!("Up {away}"));
        assert_eq!(stage.open(), 3, "{edge}");
        stage.app.window(2);
        stage.app.press("Escape");
        assert_eq!(stage.open(), 2, "{edge}");
        stage.app.window(0);
        let [x, y, width, height] = stage.app.find(Role::Button, "Web, 2 windows").place().unwrap();
        let from = (f64::from(x + width / 2), f64::from(y + height / 2));
        stage.app.drag_by(from, Vector::new(by, 0.0));
        stage.app.expect(Role::MenuItem, "Close both windows");
    }
}

#[test]
fn a_drag_along_a_column_orders_its_pins() {
    let mut stage = stage(r#""edge": "left""#);
    let [x, y, width, height] = stage.app.find(Role::Button, "Terminal").place().unwrap();
    let from = (f64::from(x + width / 2), f64::from(y + height / 2));
    stage.app.drag_by(from, Vector::new(0.0, 45.0));
    let pinned = stage.settings()["taskbar"]["pinned"].clone();
    assert_eq!(pinned, json!(["web", "terminal", "notes"]));
}

#[test]
fn a_column_has_every_sign_in_it_and_the_marks_of_its_buttons() {
    for (name, bar) in [
        ("signs", r#""hidden_icons": ["network"], "battery_percent": true"#),
        ("signs-titles", r#""labels": "always""#),
        ("signs-clear", r#""transparency": 100, "size": 56"#),
    ] {
        let mut stage = stage(&format!(r#""edge": "left", {bar}"#));
        let of = |id, app: &str, progress, badge| ShellWindow {
            progress: (progress, 640),
            badge,
            ..window(id, app)
        };
        stage.windows(vec![
            of(1, "web", Progress::Normal, 0),
            of(2, "notes", Progress::None, 7),
            with(of(3, "photos", Progress::None, 0), state::ATTENTION),
        ]);
        stage.app.tell_shell(ShellEvent::Acting { names: vec!["Editor helper".into()], more: 1 });
        stage.app.settle();
        stage.app.snapshot(&format!("taskbar-left-{name}"));
    }
}

#[test]
fn a_row_with_titles_has_the_marks_of_each_window_at_its_own_button() {
    let mut stage = stage(r#""labels": "always", "size": 48"#);
    let of = |id, progress, badge| ShellWindow { progress, badge, ..window(id, "web") };
    stage.windows(vec![
        of(1, (Progress::Normal, 300), 0),
        with(of(2, (Progress::None, 0), 12), state::ACTIVE),
        of(3, (Progress::Failed, 900), 0),
        with(window(4, "photos"), state::ATTENTION),
    ]);
    stage.app.expect(Role::Button, "web 1, Web, 30 percent done");
    stage.app.expect(Role::Button, "web 2, Web, 12 waiting");
    stage.app.snapshot("taskbar-titles-marks");
}
