// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Going through the view with the keyboard, and selecting and copying the
//! text of a side.

use super::*;
use crate::testing::Modifiers;

/// The name of what the keyboard is at.
fn at(app: &mut TestApp) -> String {
    app.focused().expect("the keyboard is in the view").text()
}

#[test]
fn f7_goes_from_change_to_change_and_says_each() {
    let (mut app, _) = Review::new(&versions()).shown(600);
    assert_eq!(at(&mut app), WENT, "it begins at the first");
    let before = app.announcements().len();
    app.press("F7");
    assert_eq!(at(&mut app), EXTRA);
    app.press("F7");
    assert_eq!(at(&mut app), "Line 50, removed, line 50");
    app.press("Shift+F7 Shift+F7");
    assert_eq!(at(&mut app), WENT);
    let told = ["Added, line 22", "Removed, line 50", "Added, line 22", "Changed, line 20"];
    assert_eq!(said(&mut app, before), told);
}

#[test]
fn past_the_last_change_and_the_first_the_app_hears_of_it() {
    let (mut app, told) = Review::new(&versions()).dressed(with_all).shown(600);
    app.press("Shift+F7 F7 F7 F7");
    assert_eq!(told.take(), [Do::GoOn(PastEnd::Previous), Do::GoOn(PastEnd::Next)]);
}

#[test]
fn past_the_first_change_the_person_hears_that_it_is_the_first() {
    let (mut app, told) = Review::new(&versions()).shown(600);
    let before = app.announcements().len();
    app.press("Shift+F7");
    assert_eq!(said(&mut app, before), ["This is the first change."]);
    assert_eq!(told.take(), []);
}

#[test]
fn up_and_down_stop_at_lines_folds_and_headings() {
    let (mut app, _) = Review::new(&versions()).dressed(with_all).shown(600);
    app.press("Ctrl+Home");
    let mut stops = vec![at(&mut app)];
    for _ in 0..2 {
        app.press("Down");
        stops.push(at(&mut app));
    }
    assert_eq!(stops, ["part at 17", "Line 17, line 17", "Line 18, line 18"]);
    app.press("Up Up");
    assert_eq!(at(&mut app), "part at 17");
    app.press("Ctrl+End");
    assert_eq!(at(&mut app), "Show All", "no part is below the last lines");
}

#[test]
fn left_and_right_go_through_what_a_heading_offers() {
    let (mut app, told) = Review::new(&versions()).dressed(with_all).shown(600);
    app.press("Ctrl+Home Right");
    assert_eq!(at(&mut app), "Show 16 lines left out");
    app.press("Right");
    assert_eq!(at(&mut app), "Discard…");
    app.press("Enter");
    assert_eq!(told.take(), [Do::Discard(16)]);
    app.press("Right");
    assert_eq!(at(&mut app), "Line 17, line 17");
}

#[test]
fn the_keyboard_comes_to_the_last_of_the_lines_that_a_heading_shows() {
    let (mut app, told) = Review::new(&versions()).dressed(with_all).shown(600);
    app.press("Ctrl+Home Right Enter");
    assert_eq!(at(&mut app), "Line 16, line 16");
    app.press("Enter");
    assert_eq!(told.take(), [Do::Choose(Side::New, 15..16)], "and not what the heading offers");
    app.press("Shift+End Ctrl+C");
    assert_eq!(copied(&mut app), "line 16");
    app.press("Down");
    assert_eq!(at(&mut app), "part at 17");
}

#[test]
fn a_fold_opens_by_the_keyboard_and_the_cursor_stays_near() {
    let (mut app, _) = Review::new(&versions()).shown(600);
    app.press("Ctrl+Home Enter");
    app.expect_none(Role::Group, "16 lines are the same");
    app.press("Shift+End Ctrl+C");
    assert_eq!(copied(&mut app), "line 1", "it is in the first line that came");
    app.press("Ctrl+Home");
    assert_eq!(at(&mut app), "Line 1, line 1");
}

#[test]
fn right_at_the_end_of_an_old_line_crosses_to_the_new_side_and_left_back() {
    let (mut app, _) = Review::new(&versions()).shown(900);
    app.press("Shift+F7 Home Left");
    assert_eq!(at(&mut app), WENT);
    app.press("End Right");
    assert_eq!(at(&mut app), CAME);
    app.press("Left");
    assert_eq!(at(&mut app), WENT);
}

#[test]
fn side_by_side_up_and_down_stay_on_the_side() {
    let (mut app, _) = Review::new(&versions()).shown(900);
    app.press("F7 Shift+F7 Home");
    if at(&mut app) != WENT {
        app.press("Left");
    }
    assert_eq!(at(&mut app), WENT);
    app.press("Down Down");
    assert_eq!(at(&mut app), "Line 22, line 22", "the side has no line beside the one that came");
}

#[test]
fn a_page_goes_a_view_on_and_comes_back() {
    let (mut app, _) = Review::new(&versions()).dressed(|view| view.whole(true)).shown(600);
    app.press("Ctrl+Home PageDown");
    let there = at(&mut app);
    let line: usize = there.split([' ', ',']).nth(1).and_then(|line| line.parse().ok()).unwrap();
    assert!((15..=20).contains(&line), "{there}");
    app.press("PageDown PageDown PageDown PageDown");
    assert_eq!(at(&mut app), "Line 60, line 60");
    app.press("PageUp PageUp PageUp PageUp PageUp");
    assert_eq!(at(&mut app), "Line 1, line 1");
}

#[test]
fn what_is_copied_is_the_text_of_one_side_without_signs_and_numbers() {
    let (mut app, _) = Review::new(&versions()).shown(600);
    app.press("Shift+Down Shift+Down Shift+End Ctrl+C");
    assert_eq!(copied(&mut app), "line 20\nline 21");
    app.press("Escape Ctrl+Home Down Down Down Down Down");
    assert_eq!(at(&mut app), CAME);
    app.press("Shift+Down Shift+Down Shift+End Ctrl+C");
    assert_eq!(copied(&mut app), "line twenty\nline 21\nextra");
}

#[test]
fn ctrl_a_selects_the_whole_side_with_what_is_folded() {
    let (mut app, _) = Review::new(&versions()).shown(600);
    app.press("Ctrl+A Ctrl+C");
    let whole: Vec<String> = (1..=60).map(|line| format!("line {line}")).collect();
    assert_eq!(copied(&mut app), whole.join("\n") + "\n");
}

#[test]
fn a_drag_over_text_selects_it() {
    let (mut app, _) = Review::new(&versions()).shown(600);
    let [x, y, _, height] = place(&mut app, CAME);
    let text = x + 8.0 + 14.0 + 8.0 + 2.0 * (3.0 * 7.2 + 8.0) + 2.0 * 7.2 + 4.0;
    let middle = y + height / 2.0;
    app.press_at((text + 1.0, middle));
    app.drag_to((text + 4.0 * 7.2, middle));
    app.release_at((text + 4.0 * 7.2, middle));
    app.press("Ctrl+C");
    assert_eq!(copied(&mut app), "line");
}

#[test]
fn copy_with_nothing_selected_cannot_run() {
    let (mut app, _) = Review::new(&versions()).shown(600);
    app.press("Ctrl+C");
    assert!(app.clipboard().is_none());
}

#[test]
fn a_press_with_shift_selects_on_from_the_cursor() {
    let (mut app, _) = Review::new(&versions()).shown(600);
    let text = |app: &mut TestApp, name: &str| {
        let [x, y, _, height] = place(app, name);
        (x + 100.0, y + height / 2.0)
    };
    let (from, to) = (text(&mut app, CAME), text(&mut app, EXTRA));
    app.press_at(from);
    app.release_at(from);
    click_at(&mut app, to, Modifiers::SHIFT);
    app.press("Ctrl+C");
    let copied = copied(&mut app);
    assert!(copied.contains("\nline 21\n"), "{copied:?}");
}
