// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Finding in two versions: the order that the matches are in, the folds they
//! open, and the bar with the keys, the pointer and the reader.

use std::time::Duration;

use super::*;
use crate::Standard;
use crate::access::Action;
use crate::layout::{Vector, scroll};

/// The view with the bar open for `words`.
fn finding(versions: &Versions, width: u32, words: &str) -> TestApp {
    let (mut app, _) = Review::new(versions).shown(width);
    app.press("Ctrl+F");
    app.type_text(words);
    app
}

/// Waits for the bar to say `count`, for a search that goes on past the frame.
fn counts(app: &mut TestApp, count: &str) {
    for _ in 0..2000 {
        app.settle();
        if app.has(Role::Label, count) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
        app.advance(Duration::from_millis(20));
    }
    app.expect(Role::Label, count);
}

/// Where the person is once the bar is closed, and what is selected there.
fn left_at(app: &mut TestApp) -> (String, String) {
    if app.has(Role::TextField, "Find") {
        app.press("Escape");
    }
    app.press("Ctrl+C");
    let line = app.focused().expect("the keyboard is in the view").text();
    (line, copied(app))
}

#[test]
fn what_went_is_found_before_what_came_and_what_is_the_same_once() {
    for width in [600, 900] {
        let mut app = finding(&versions(), width, "line");
        // 58 lines are the same, two went and one came. Side by side the
        // keyboard begins on the new one.
        if width == 900 {
            counts(&mut app, "21 of 61");
            app.press("Shift+Enter");
        }
        counts(&mut app, "20 of 61");
        assert_eq!(left_at(&mut app), (WENT.to_owned(), "line".to_owned()), "{width}");
        app.press("F3");
        assert_eq!(left_at(&mut app), (CAME.to_owned(), "line".to_owned()), "{width}");
        app.press("F3");
        assert_eq!(left_at(&mut app).0, "Line 21, line 21", "{width}");
        app.press("Shift+F3 Shift+F3 Ctrl+F");
        counts(&mut app, "20 of 61");
        app.press("Shift+Enter");
        counts(&mut app, "19 of 61");
    }
}

#[test]
fn after_the_last_match_comes_the_first() {
    let mut app = finding(&versions(), 600, "line 2");
    // Lines 2 and 20 to 29, of which the person is at line 20.
    counts(&mut app, "2 of 11");
    app.press("Shift+Enter Shift+Enter");
    counts(&mut app, "11 of 11");
    app.press("Enter");
    counts(&mut app, "1 of 11");
}

#[test]
fn in_changes_only_leaves_out_what_is_the_same() {
    let mut app = finding(&versions(), 600, "line");
    app.click(Role::ToggleButton, "In changes only");
    assert!(app.find(Role::ToggleButton, "In changes only").is_checked());
    counts(&mut app, "1 of 3");
    app.press("F3 F3");
    counts(&mut app, "3 of 3");
    assert_eq!(left_at(&mut app).0, "Line 50, removed, line 50");
}

#[test]
fn what_changed_nowhere_cannot_be_searched_alone_and_says_why() {
    let mut app = finding(&of_texts("one\n", "one\n"), 900, "one");
    counts(&mut app, "1 of 1");
    let only = app.find(Role::ToggleButton, "In changes only").reason();
    assert_eq!(only, "Nothing changed.");
    app.click(Role::ToggleButton, "In changes only");
    assert!(!app.find(Role::ToggleButton, "In changes only").is_checked());
}

#[test]
fn a_match_opens_the_fold_it_is_in() {
    let mut app = finding(&versions(), 600, "line 30");
    counts(&mut app, "1 of 1");
    assert_eq!(left_at(&mut app), ("Line 31, line 30".to_owned(), "line 30".to_owned()));
    app.press("Ctrl+Home");
    app.expect(Role::Group, "16 lines are the same");
}

#[test]
fn a_heading_shows_the_lines_that_a_match_is_in() {
    let (mut app, _) = Review::new(&versions()).dressed(with_all).shown(600);
    app.press("Ctrl+F");
    app.type_text("line 3");
    // Line 3 and lines 30 to 39, and the person was at line 20.
    counts(&mut app, "2 of 11");
    app.press("Shift+Enter");
    assert_eq!(left_at(&mut app).0, "Line 3, line 3");
}

#[test]
fn a_pattern_goes_over_the_lines_of_one_version() {
    let mut app = finding(&versions(), 900, r"line 21\nextra\nline \d+$");
    app.click(Role::ToggleButton, "Pattern");
    counts(&mut app, "1 of 1");
    assert_eq!(left_at(&mut app).1, "line 21\nextra\nline 22");
    app.press("Ctrl+F");
    assert_eq!(app.find(Role::TextField, "Find").value(), r"line 21\nextra\nline \d+$");
}

#[test]
fn the_switches_say_what_counts_as_a_match() {
    let mut app = finding(&of_texts("One one\n", "One ones\n"), 600, "one");
    counts(&mut app, "1 of 4");
    app.click(Role::ToggleButton, "Match case");
    counts(&mut app, "1 of 2");
    app.click(Role::ToggleButton, "Whole words");
    counts(&mut app, "1 of 1");
    app.press("F3");
    let before = app.announcements().len();
    app.find(Role::Button, "Next match").perform(Action::Default);
    assert_eq!(said(&mut app, before), ["1 of 1"]);
}

#[test]
fn other_versions_are_searched_while_the_bar_is_open() {
    let mut app = finding(&versions(), 600, "twenty");
    counts(&mut app, "1 of 1");
    let none = of_texts("one\n", "two\n");
    app.run(Do::Show(none));
    counts(&mut app, "Nothing found");
    assert!(!app.find(Role::Button, "Next match").reason().is_empty());
    app.run(Do::Show(of_texts("twenty\n", "twenty\ntwenty\n")));
    counts(&mut app, "2 found");
    app.press("Escape");
    app.run(Do::Show(versions()));
    app.press("F3");
    assert_eq!(left_at(&mut app), (CAME.to_owned(), "twenty".to_owned()));
}

#[test]
fn a_large_text_is_searched_on_while_the_window_goes_on() {
    let old: Vec<String> = (0..120_000).map(|line| format!("accent {line}")).collect();
    let mut new = old.clone();
    new[60_000] = "another accent".to_owned();
    let mut app = finding(&compared(&old, &new), 600, "accent");
    counts(&mut app, "60,001 of 120,001");
    app.press("Enter");
    counts(&mut app, "60,002 of 120,001");
}

#[test]
fn the_keys_of_the_bar_do_nothing_to_the_lines() {
    let (mut app, told) = Review::new(&versions()).dressed(with_all).shown(600);
    app.press("Ctrl+F");
    app.type_text("line twenty");
    app.press("Enter Space Tab Space");
    assert!(app.find(Role::ToggleButton, "Match case").is_checked(), "Tab stays in the bar");
    assert_eq!(told.take(), []);
    app.press("Escape Enter");
    assert_eq!(told.take(), [Do::Choose(Side::New, 19..20)], "the line has the keyboard again");
}

#[test]
fn what_scrolled_under_the_bar_is_not_pressed_there() {
    fn replies(view: DiffEditor<Do>) -> DiffEditor<Do> {
        view.whole(true).note(Side::New, 19, button(Do::Reply))
    }
    let (mut app, told) = Review::new(&versions()).dressed(replies).shown(600);
    app.press("Ctrl+F");
    let bar = app.find(Role::ToggleButton, "Pattern").place().expect("it shows").map(f64::from);
    let bottom = bar[1] + bar[3];
    let note = app.find(Role::Button, "Reply").place().expect("it shows").map(f64::from);
    app.scroll(Role::List, "Changes", Vector::new(0.0, note[1] - bottom + 8.0));
    let place = app.find(Role::Button, "Reply").place().expect("it is laid out").map(f64::from);
    let at = (place[0] + place[2] / 2.0, place[1] + place[3] / 2.0);
    assert!(at.1 < bottom + 8.0, "its middle is under the bar: {at:?}");
    app.press_at(at);
    app.release_at(at);
    assert_eq!(told.take(), []);
}

#[test]
fn a_selection_dragged_to_the_edge_goes_on_as_time_passes() {
    let (mut app, _) = Review::new(&versions()).dressed(|view| view.whole(true)).shown(600);
    let [x, y, width, height] = place(&mut app, "Line 21, line 21");
    app.press_at((x + width / 2.0, y + height / 2.0));
    app.drag_to((x + width / 2.0, 398.0));
    for _ in 0..200 {
        app.advance(Duration::from_millis(16));
    }
    app.release_at((x + width / 2.0, 398.0));
    app.press("Ctrl+C");
    assert!(copied(&mut app).contains("line 55"), "it scrolled on below the view");
}

#[test]
fn a_view_that_does_not_scroll_has_what_is_around_it_show_the_match() {
    struct Page(Versions);
    impl Component for Page {
        type Command = Do;

        fn view(&self) -> Element<Do> {
            scroll(col![
                diff_editor(&self.0).whole(true).accessible_name(Text::verbatim("Changes"))
            ])
            .into_element()
        }

        fn run(&mut self, _: Do, _: &mut Cx<Page>) {}
    }
    let mut app = TestApp::showing(Page(versions()));
    app.resize(600, 300);
    app.settle();
    app.press("Tab Ctrl+F");
    app.type_text("line 58");
    counts(&mut app, "1 of 1");
    let [_, y, _, height] = place(&mut app, "Line 58, line 58");
    assert!(y >= 0.0 && y + height <= 300.0, "{y}");
}

#[test]
fn find_runs_by_its_command() {
    let (mut app, _) = Review::new(&versions()).shown(600);
    app.run_standard(Standard::Find);
    app.expect(Role::TextField, "Find");
}
