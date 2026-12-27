// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The previews over a button, the strip at the taskbar's end and the marks
//! on a button, with the pointer and the keyboard.

use std::time::Duration;

use dukui::layout::Vector;

use window_protocols::shell::Progress;

use crate::desk::PreviewCommand;
use crate::taskbar::{Key, Who};

use super::*;

const WEB: &str = "Web, 3 windows";

/// A window of `app` with the title `title`, 800 by 500.
fn titled(id: u64, app: &str, title: &str) -> ShellWindow {
    ShellWindow { title: title.to_owned(), place: (40, 40, 800, 500), ..window(id, app) }
}

/// The three windows of the drawing.
fn three() -> Vec<ShellWindow> {
    vec![
        titled(1, "web", "Projects"),
        titled(2, "web", "Duke photos"),
        titled(3, "web", "Downloads"),
    ]
}

fn desktop_with(windows: Vec<ShellWindow>) -> Stage {
    let mut stage = Stage::new(&["terminal", "web", "notes"]);
    stage.windows(windows);
    stage.app.settle();
    stage.asked();
    stage
}

fn wait(stage: &mut Stage, millis: u64) {
    stage.app.advance(Duration::from_millis(millis));
    stage.app.settle();
}

/// Rests the pointer on the button `name` until its previews show, and goes
/// on in their window.
fn rest_on(stage: &mut Stage, name: &str) {
    stage.app.hover(Role::Button, name);
    wait(stage, 400);
    assert_eq!(stage.app.windows(), 3, "the previews are open");
    stage.app.window(2);
}

fn open_web() -> Stage {
    let mut stage = desktop_with(three());
    rest_on(&mut stage, WEB);
    stage
}

#[test]
fn a_rest_of_400_ms_opens_a_card_for_each_window() {
    let mut stage = desktop_with(three());
    stage.app.hover(Role::Button, WEB);
    wait(&mut stage, 399);
    assert_eq!(stage.open(), 2);
    wait(&mut stage, 1);
    assert_eq!(stage.open(), 3);
    stage.app.window(2);
    stage.app.expect(Role::ListItem, "Duke photos, Web");
    let shown: Vec<_> = stage.app.window_pictures().iter().map(|one| one.of).collect();
    assert_eq!(shown.len(), 3);
}

#[test]
fn a_press_on_a_button_with_several_windows_opens_them_at_once() {
    let mut stage = desktop_with(three());
    stage.app.click(Role::Button, WEB);
    assert_eq!(stage.open(), 3);
    assert!(stage.asked().is_empty(), "no window is shown by it");
}

#[test]
fn a_press_on_a_card_shows_the_window_and_closes_the_previews() {
    let mut stage = open_web();
    stage.app.click(Role::ListItem, "Duke photos, Web");
    assert!(matches!(stage.asked()[..], [ShellRequest::Activate(2)]));
    assert_eq!(stage.open(), 2);
}

#[test]
fn the_middle_button_and_the_cross_close_the_window_of_a_card() {
    let mut stage = open_web();
    stage.app.middle_click(Role::ListItem, "Projects, Web");
    assert!(matches!(stage.asked()[..], [ShellRequest::Close(1)]));
    stage.app.hover(Role::ListItem, "Downloads, Web");
    stage.app.click(Role::Button, "Close window");
    assert!(matches!(stage.asked()[..], [ShellRequest::Close(3)]));
}

#[test]
fn a_right_press_on_a_card_opens_the_windows_menu() {
    let mut stage = open_web();
    stage.app.right_click(Role::ListItem, "Projects, Web");
    assert!(matches!(stage.asked()[..], [ShellRequest::OpenMenu(1, ScreenId(1), _)]));
}

#[test]
fn a_rest_of_500_ms_on_a_card_peeks_at_its_window_until_another_is_chosen() {
    let mut stage = open_web();
    stage.app.hover(Role::ListItem, "Projects, Web");
    wait(&mut stage, 500);
    assert!(matches!(stage.asked()[..], [ShellRequest::Peek(1, true)]));
    stage.app.hover(Role::ListItem, "Downloads, Web");
    assert!(matches!(stage.asked()[..], [ShellRequest::Peek(1, false)]));
}

#[test]
fn the_previews_stay_while_the_pointer_is_on_a_card() {
    let mut stage = open_web();
    // The way there is over what is no card, for less than 300 ms.
    stage.app.window(0);
    stage.app.hover(Role::Button, "Volume 60%");
    stage.app.window(2);
    stage.app.hover(Role::ListItem, "Projects, Web");
    wait(&mut stage, 1000);
    assert_eq!(stage.open(), 3);
}

#[test]
fn the_menu_of_a_button_opens_with_no_previews_over_it() {
    for waited in [100, 1000] {
        let mut stage = desktop_with(three());
        stage.app.hover(Role::Button, WEB);
        wait(&mut stage, waited);
        stage.app.window(0);
        stage.app.right_click(Role::Button, WEB);
        wait(&mut stage, 1000);
        assert_eq!(stage.open(), 2, "after {waited} ms");
        stage.app.expect(Role::MenuItem, "Close all 3 windows");
    }
}

#[test]
fn another_button_changes_open_previews_at_once() {
    let mut windows = three();
    windows.push(titled(4, "notes", "Shopping"));
    let mut stage = desktop_with(windows);
    rest_on(&mut stage, WEB);
    stage.app.window(0);
    stage.app.hover(Role::Button, "Notes, 1 window");
    stage.app.settle();
    stage.app.window(2);
    stage.app.expect(Role::ListItem, "Shopping, Notes");
}

#[test]
fn the_previews_close_300_ms_after_the_pointer_left() {
    let mut stage = desktop_with(three());
    stage.app.hover(Role::Button, WEB);
    wait(&mut stage, 400);
    stage.app.hover(Role::Button, "Volume 60%");
    wait(&mut stage, 299);
    assert_eq!(stage.open(), 3);
    wait(&mut stage, 1);
    assert_eq!(stage.open(), 2);
}

#[test]
fn the_keyboard_opens_them_moves_shows_and_closes_windows() {
    let mut stage = desktop_with(three());
    stage.key(ShellKeyKind::Taskbar, 0);
    stage.app.press("Tab");
    stage.app.press("Up");
    stage.app.settle();
    stage.app.window(2);
    assert!(stage.app.find(Role::ListItem, "Projects, Web").is_selected());
    stage.app.press("Right");
    assert!(stage.app.find(Role::ListItem, "Duke photos, Web").is_selected());
    stage.app.press("Delete");
    assert!(matches!(stage.asked()[..], [ShellRequest::Close(2)]));
    stage.app.press("Enter");
    assert!(matches!(stage.asked()[..], [ShellRequest::Activate(2)]));
}

#[test]
fn the_menu_key_opens_the_menu_of_the_chosen_window() {
    let mut stage = desktop_with(three());
    stage.key(ShellKeyKind::Taskbar, 0);
    stage.app.press("Tab");
    stage.app.press("Up");
    stage.app.settle();
    stage.app.window(2);
    stage.app.press("Shift+F10");
    assert!(matches!(stage.asked()[..], [ShellRequest::OpenMenu(1, ScreenId(1), _)]));
}

#[test]
fn escape_goes_back_to_the_button() {
    let mut stage = desktop_with(three());
    stage.key(ShellKeyKind::Taskbar, 0);
    stage.app.press("Tab");
    stage.app.press("Down");
    stage.app.settle();
    stage.app.window(2);
    stage.app.press("Escape");
    assert_eq!(stage.open(), 2);
    stage.app.window(0);
    assert!(stage.app.find(Role::Button, WEB).has_focus());
}

/// Windows of the web app, of which two are a layout group with one of
/// Notes.
fn grouped() -> Vec<ShellWindow> {
    let mut windows = three();
    windows.truncate(2);
    windows.push(titled(4, "notes", "Shopping"));
    windows[0].group = 7;
    windows[0].place = (0, 0, 850, 720);
    windows[2].group = 7;
    windows[2].place = (850, 0, 430, 720);
    windows
}

#[test]
fn a_layout_group_has_a_card_that_brings_all_of_it_back() {
    let mut stage = desktop_with(grouped());
    rest_on(&mut stage, "Web, 2 windows");
    stage.app.click(Role::ListItem, "Web and Notes, group of 2 windows");
    assert!(matches!(stage.asked()[..], [ShellRequest::ShowGroup(7)]));
}

#[test]
fn a_layout_groups_close_button_closes_all_its_windows() {
    let mut stage = desktop_with(grouped());
    rest_on(&mut stage, "Web, 2 windows");
    stage.app.hover(Role::ListItem, "Web and Notes, group of 2 windows");
    stage.app.click(Role::Button, "Close both windows");
    assert!(matches!(stage.asked()[..], [ShellRequest::Close(1), ShellRequest::Close(4)]));
}

#[test]
fn a_rest_on_the_strip_looks_through_the_windows_until_the_pointer_leaves() {
    let mut stage = desktop_with(three());
    stage.set(r#"{"taskbar": {"pinned": ["terminal", "web", "notes"], "look_through": true}}"#);
    stage.asked();
    stage.app.hover(Role::Button, "Show the desktop");
    wait(&mut stage, 500);
    assert!(matches!(stage.asked()[..], [ShellRequest::LookThrough(ScreenId(1), true)]));
    stage.app.hover(Role::Button, "Volume 60%");
    stage.app.settle();
    assert!(matches!(stage.asked()[..], [ShellRequest::LookThrough(ScreenId(1), false)]));
}

#[test]
fn a_drag_upward_on_a_button_opens_its_menu() {
    let mut stage = desktop_with(three());
    let [x, y, width, height] = stage.app.find(Role::Button, WEB).place().expect("it shows");
    let from = (f64::from(x + width / 2), f64::from(y + height / 2));
    stage.app.drag_by(from, Vector::new(0.0, -30.0));
    stage.app.settle();
    stage.app.expect(Role::MenuItem, "Close all 3 windows");
}

/// A button with each kind of progress, and one with a badge.
fn marked() -> Stage {
    let of = |id, app: &str, progress, badge| ShellWindow { progress, badge, ..window(id, app) };
    desktop_with(vec![
        of(1, "terminal", (Progress::Normal, 640), 0),
        of(2, "web", (Progress::Paused, 300), 0),
        of(3, "notes", (Progress::Failed, 900), 0),
        of(4, "mail", (Progress::Busy, 0), 0),
        of(5, "music", (Progress::None, 0), 3),
        of(6, "photos", (Progress::None, 0), 250),
    ])
}

#[test]
fn the_reader_hears_the_progress_and_the_badge_in_a_buttons_name() {
    let mut stage = marked();
    stage.app.expect(Role::Button, "Terminal, 1 window, 64 percent done");
    stage.app.expect(Role::Button, "Web, 1 window, paused at 30 percent");
    stage.app.expect(Role::Button, "Notes, 1 window, failed at 90 percent");
    stage.app.expect(Role::Button, "Mail, 1 window, busy");
    stage.app.expect(Role::Button, "Music, 1 window, 3 waiting");
}

#[test]
fn a_button_shows_each_kind_of_progress_and_a_badge() {
    pictures("taskbar-marks", marked, |_| {});
}

#[test]
fn the_previews_of_three_windows_are_as_drawn() {
    let open = |stage: &mut Stage| {
        rest_on(stage, WEB);
        stage.app.hover(Role::ListItem, "Duke photos, Web");
    };
    pictures("previews", || desktop_with(three()), open);
}

#[test]
fn the_previews_say_when_contents_are_hidden_and_dim_what_is_minimized() {
    let windows = || {
        let mut windows = three();
        windows[0] = with(windows[0].clone(), state::PRIVATE);
        windows[1] = with(windows[1].clone(), state::MINIMIZED);
        windows[2] = with(windows[2].clone(), state::STUCK);
        desktop_with(windows)
    };
    let open = |stage: &mut Stage| rest_on(stage, WEB);
    pictures("previews-states", windows, open);
}

#[test]
fn a_window_with_something_not_saved_says_so_under_its_picture() {
    let windows = || {
        let mut windows = three();
        windows[1] = with(windows[1].clone(), state::EDITED);
        desktop_with(windows)
    };
    let open = |stage: &mut Stage| {
        rest_on(stage, WEB);
        stage.app.expect(Role::ListItem, "Duke photos, Web, not saved yet");
    };
    pictures("previews-unsaved", windows, open);
}

#[test]
fn more_than_twelve_windows_are_a_list_of_titles() {
    let many = || {
        let windows = (1..=13).map(|id| titled(id, "web", &format!("Folder {id}"))).collect();
        desktop_with(windows)
    };
    let open = |stage: &mut Stage| {
        rest_on(stage, "Web, 13 windows");
        stage.app.hover(Role::ListItem, "Folder 2, Web");
    };
    pictures("previews-list", many, open);
}

#[test]
fn a_group_has_a_card_with_all_its_windows() {
    let open = |stage: &mut Stage| {
        rest_on(stage, "Web, 2 windows");
        stage.app.hover(Role::ListItem, "Web and Notes, group of 2 windows");
    };
    pictures("previews-group", || desktop_with(grouped()), open);
}

#[test]
fn previews_follow_the_pointer_to_another_screen_s_taskbar() {
    let mut stage = Stage::new(&["web"]);
    stage.app.set_screens(vec![screen(1), screen(2)]);
    let mut windows = three();
    windows[2].screen = Some(ScreenId(2));
    stage.windows(windows);
    stage.app.settle();
    let rest = |stage: &mut Stage, screen: u32| {
        let key = Key { who: Who::Launcher("web".into()), elevated: false };
        let rest = PreviewCommand::Rest(ScreenId(screen), key.into());
        stage.app.run(DeskCommand::Preview(rest));
        wait(stage, 400);
    };
    rest(&mut stage, 1);
    let open = stage.open();
    rest(&mut stage, 2);
    assert_eq!(stage.open(), open, "one panel closed and the other opened");
    stage.app.window(open - 1);
    stage.app.expect(Role::ListItem, "Downloads, Web");
}

#[test]
fn a_rest_on_a_pinned_app_whose_last_window_closes_opens_nothing() {
    let mut stage = desktop_with(vec![titled(4, "notes", "Shopping")]);
    stage.app.hover(Role::Button, "Notes, 1 window");
    wait(&mut stage, 100);
    stage.windows(Vec::new());
    wait(&mut stage, 400);
    assert_eq!(stage.open(), 2);
}

#[test]
fn the_wheel_scrolls_a_list_that_is_longer_than_the_screen() {
    let windows = (1..=40).map(|id| titled(id, "web", &format!("Page {id}"))).collect();
    let mut stage = desktop_with(windows);
    rest_on(&mut stage, "Web, 40 windows");
    stage.app.expect(Role::ListItem, "Page 1, Web");
    stage.app.expect_none(Role::ListItem, "Page 40, Web");
    for _ in 0..20 {
        stage.app.scroll(Role::List, "Windows", Vector::new(0.0, 60.0));
        stage.app.settle();
        stage.app.window(2);
    }
    stage.app.expect(Role::ListItem, "Page 40, Web");
    stage.app.expect_none(Role::ListItem, "Page 1, Web");
    stage.app.hover(Role::ListItem, "Page 39, Web");
    stage.app.settle();
    stage.app.window(2);
    stage.app.expect(Role::ListItem, "Page 40, Web");
    stage.app.scroll(Role::List, "Windows", Vector::new(0.0, -60.0));
    stage.app.settle();
    stage.app.window(2);
    stage.app.expect_none(Role::ListItem, "Page 40, Web");
}

#[test]
fn a_clock_that_is_set_back_holds_up_neither_the_previews_nor_the_super_button() {
    let mut stage = desktop_with(three());
    stage.app.click(Role::PopupButton, "Super menu");
    stage.app.settle();
    assert_eq!(stage.open(), 3, "the menu");
    stage.key(ShellKeyKind::Menu, 0);
    stage.app.settle();
    assert_eq!(stage.open(), 2);
    let back = "2020-01-01T00:00:00Z".parse().unwrap();
    stage.app.set_now(back);
    wait(&mut stage, 200);
    stage.app.window(0);
    stage.app.click(Role::PopupButton, "Super menu");
    stage.app.settle();
    assert_eq!(stage.open(), 3, "the menu opens again");
    stage.key(ShellKeyKind::Menu, 0);
    stage.app.settle();
    stage.app.window(0);
    rest_on(&mut stage, WEB);
}
