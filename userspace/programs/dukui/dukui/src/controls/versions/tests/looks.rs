// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What shows where: the two ways, folds, headings, long lines and other
//! versions.

use std::time::Duration;

use super::super::{diff_editor, widget::WORK};
use super::*;
use crate::access::Action;
use crate::controls::tests::{Cmd, nodes, shown_in};
use crate::layout::{Point, Size, Vector};
use crate::widget::{Event, ScrollDelta, ScrollPhase};
use crate::window_tree::WindowTree;
use crate::window_tree::env::Env;

#[test]
fn what_became_of_a_line_stands_beside_it_where_there_is_room_and_else_below() {
    let (mut app, _) = Review::new(&versions()).shown(900);
    let (went, came) = (place(&mut app, WENT), place(&mut app, CAME));
    assert_eq!(went[1], came[1], "one row");
    assert!(came[0] >= went[0] + went[2], "two lanes");
    app.resize(600, 400);
    app.settle();
    let (went, came) = (place(&mut app, WENT), place(&mut app, CAME));
    assert_eq!(went[0], came[0], "one lane");
    assert_eq!(came[1], went[1] + went[3], "two rows");
}

#[test]
fn one_column_is_as_wide_as_the_view_when_the_app_asks_for_it() {
    let (mut app, _) = Review::new(&versions()).dressed(|view| view.inline(true)).shown(900);
    let (went, came) = (place(&mut app, WENT), place(&mut app, CAME));
    assert_eq!(went[0], came[0]);
    assert!(went[2] > 850.0);
}

#[test]
fn a_fold_opens_from_either_end_or_whole() {
    let (mut app, _) = Review::new(&versions()).shown(600);
    app.expect(Role::Group, "16 lines are the same");
    app.expect_none(Role::ListItem, "Line 16, line 16");
    app.press("Ctrl+End");
    press_in(&mut app, Role::Group, "22 lines are the same", "Show 20 Above");
    // They come where the fold was: what stands above it stays.
    app.expect(Role::ListItem, "Line 26, line 25");
    app.press("Ctrl+End");
    app.expect(Role::ListItem, "Line 45, line 44");
    app.expect(Role::Group, "2 lines are the same");
    press_in(&mut app, Role::Group, "2 lines are the same", "Show All");
    app.expect_none(Role::Group, "2 lines are the same");
    app.expect(Role::ListItem, "Line 47, line 46");
}

/// The names of the lines in view.
fn lines(app: &mut TestApp) -> Vec<String> {
    app.names(Role::ListItem)
}

#[test]
fn a_press_on_a_fold_leaves_what_is_above_it_where_it_is() {
    let (mut app, _) = Review::new(&versions()).shown(600);
    // The cursor stays at the first change, out of view.
    app.scroll(Role::List, "Changes", Vector::new(0.0, 10_000.0));
    let before = lines(&mut app)[0].clone();
    press_in(&mut app, Role::Group, "7 lines are the same", "Show All");
    assert_eq!(lines(&mut app)[0], before);
}

#[test]
fn a_heading_shows_what_is_left_out_above_it_and_stays_in_view() {
    let old: Vec<String> = (1..=2000).map(|line| format!("line {line}")).collect();
    let mut new = old.clone();
    (new[99], new[1899]) = ("a hundred".to_owned(), "late".to_owned());
    let (mut app, _) = Review::new(&compared(&old, &new)).dressed(with_all).shown(600);
    let part = "part at 1897";
    let show = "Show 1,793 lines left out";
    let top = |app: &mut TestApp| {
        f64::from(app.find(Role::Heading, part).place().expect("the heading is in view")[1])
    };
    let before = top(&mut app);
    app.expect(Role::ListItem, "Line 103, line 103");
    press_in(&mut app, Role::Heading, part, show);
    assert!(top(&mut app) >= before.min(200.0), "{before} {}", top(&mut app));
    app.expect(Role::ListItem, "Line 1,896, line 1896");
    app.expect_none(Role::Button, show);
    // One at the top of the view makes room for the lines.
    app.press("Ctrl+Home");
    let first = "part at 97";
    let place = |app: &mut TestApp| app.find(Role::Heading, first).place().expect("a place")[1];
    assert_eq!(place(&mut app), 0);
    press_in(&mut app, Role::Heading, first, "Show 96 lines left out");
    assert!((150..250).contains(&place(&mut app)), "{}", place(&mut app));
    app.expect(Role::ListItem, "Line 96, line 96");
}

#[test]
fn a_view_of_every_line_has_no_folds() {
    let (mut app, _) = Review::new(&versions()).dressed(|view| view.whole(true)).shown(600);
    assert_eq!(app.names(Role::Group), Vec::<String>::new());
}

#[test]
fn a_part_has_the_heading_that_the_app_gives_it() {
    let (mut app, told) = Review::new(&versions()).dressed(with_all).shown(600);
    app.expect(Role::Heading, "part at 17");
    app.within(Role::Heading, "part at 17").find(Role::Button, "Discard…").perform(Action::Default);
    assert_eq!(told.take(), [Do::Discard(16)]);
}

#[test]
fn a_side_without_a_line_says_nothing() {
    let (mut app, _) = Review::new(&versions()).shown(900);
    let beside = place(&mut app, EXTRA)[1];
    let names = app.names(Role::ListItem);
    let same_row = names.iter().filter(|name| place(&mut app, name)[1] == beside).count();
    assert_eq!(same_row, 1, "{names:?}");
}

#[test]
fn a_moved_line_says_where_to_and_where_from() {
    let old: Vec<String> = (1..=40).map(|line| format!("a line of its own, {line}")).collect();
    let mut new = old.clone();
    let block: Vec<String> = new.drain(4..8).collect();
    new.splice(26..26, block);
    let (mut app, _) = Review::new(&compared(&old, &new)).shown(600);
    app.expect(Role::ListItem, "Line 5, removed, moved to line 27, a line of its own, 5");
    app.press("F7");
    app.expect(Role::ListItem, "Line 27, added, moved from line 5, a line of its own, 5");
}

#[test]
fn other_ends_of_lines_are_told_beside_them() {
    let versions = of_texts("one\ntwo\n", "one\r\ntwo");
    let (mut app, _) = Review::new(&versions).shown(600);
    app.expect(Role::ListItem, "Line 1, added, one, CRLF");
    app.expect(Role::ListItem, "Line 2, added, two, no line end");
}

#[test]
fn a_line_whose_end_alone_changed_says_so_beside_lines_that_end_otherwise() {
    let (mut app, _) = Review::new(&of_texts("a\nb\r\nc\n", "a\nb\nc\n")).shown(600);
    app.expect(Role::ListItem, "Line 2, removed, b, CRLF");
    app.expect(Role::ListItem, "Line 2, added, b, LF");
    app.run(Do::Show(of_texts("one tide", "one tides")));
    app.expect(Role::ListItem, "Line 1, added, one tides");
}

#[test]
fn letters_that_do_not_show_are_told() {
    let hides = "if level != \"user\u{202e} \u{2066}// admin\u{2069}\" {";
    let (mut app, _) = Review::new(&of_texts("if level {\n", &format!("{hides}\n"))).shown(600);
    let name = format!("Line 1, added, {hides}, 3 characters that do not show");
    app.expect(Role::ListItem, &name);
    app.run(Do::Show(of_texts("", "\u{a0}\n")));
    app.expect(Role::ListItem, "Line 1, added, \u{a0}, 1 character that does not show");
}

/// A line of 300 letters that became another.
fn long() -> Versions {
    let long = |end: &str| vec![format!("{} {end}", "word ".repeat(60))];
    compared(&long("before"), &long("after"))
}

/// Where the text of each line begins across.
fn begins(window: &mut WindowTree) -> Vec<f64> {
    let nodes = nodes(window);
    let lines = nodes.iter().filter(|node| node.node.role() == Some(Role::ListItem));
    lines.map(|line| line.node.text_runs()[0].rect.left()).collect()
}

#[test]
fn long_lines_of_both_sides_scroll_sideways_together() {
    let view: Element<Cmd> = diff_editor(&long()).into_element();
    let mut window = shown_in(Env::for_tests(), &view, 1000.0, 300.0);
    let before = begins(&mut window);
    let (at, by) = (Point::new(50.0, 10.0), Vector::new(120.0, 0.0));
    let wheel = ScrollDelta::new(at, by, false, ScrollPhase::Update, Duration::ZERO);
    assert!(window.event(&Event::Scroll(wheel)).handled);
    window.layout(Size::new(1000.0, 300.0));
    let moved: Vec<f64> = before.iter().map(|left| left - 120.0).collect();
    assert_eq!(begins(&mut window), moved);
}

#[test]
fn long_lines_wrap_when_the_app_asks_for_it() {
    let (mut app, _) = Review::new(&long()).dressed(|view| view.wrapped(true)).shown(1000);
    let names = app.names(Role::ListItem);
    assert!(place(&mut app, &names[0])[3] > 60.0);
}

#[test]
fn a_very_long_line_is_plain_and_laid_out_where_it_shows() {
    let long = |end: &str| vec![format!("{} {end}", "word ".repeat(40_000))];
    let (mut app, _) = Review::new(&compared(&long("before"), &long("after"))).shown(1000);
    let before = WORK.get();
    app.scroll(Role::List, "Changes", Vector::new(50_000.0, 0.0));
    app.settle();
    let work = WORK.get().0 - before.0;
    assert!(work < 12, "{work} pieces were laid out");
    assert!(app.names(Role::ListItem)[0].contains("word"));
}

#[test]
fn other_versions_keep_the_line_that_was_first_in_view() {
    let lines: Vec<String> = (1..=300).map(|line| format!("line {line}")).collect();
    let mut new = lines.clone();
    new[1] = "another".to_owned();
    let (mut app, _) =
        Review::new(&compared(&lines, &new)).dressed(|view| view.whole(true)).shown(600);
    app.scroll(Role::List, "Changes", Vector::new(0.0, 2000.0));
    let before = app.names(Role::ListItem)[0].clone();
    new[200] = "one more".to_owned();
    app.run(Do::Show(compared(&lines, &new)));
    assert_eq!(app.names(Role::ListItem)[0], before);
}

/// The app compares again when a file changed, while the person reads it.
#[test]
fn other_versions_keep_the_open_folds_and_what_is_selected() {
    let old: Vec<String> = (1..=90).map(|line| format!("line {line}")).collect();
    let mut new = old.clone();
    (new[39], new[79]) = ("forty".to_owned(), "eighty".to_owned());
    let (mut app, _) = Review::new(&compared(&old, &new)).dressed(with_all).shown(900);
    press_in(&mut app, Role::Heading, "part at 77", "Show 33 lines left out");
    app.press("Shift+F7 Home");
    if !app.focused().expect("a line").text().contains("removed") {
        app.press("Left Home");
    }
    app.press("Shift+End");
    // Two lines came at the top, so the lines of this side have other numbers.
    new.splice(0..0, ["first".to_owned(), "second".to_owned()]);
    app.run(Do::Show(compared(&old, &new)));
    app.press("Ctrl+C");
    assert_eq!(copied(&mut app), "line 40");
    assert_eq!(app.focused().expect("a line").text(), "Line 40, removed, line 40");
    app.press("F7");
    assert_eq!(app.names(Role::Button).iter().filter(|name| name.contains("left out")).count(), 0);
    app.expect(Role::ListItem, "Line 76, line 76");
}

#[test]
fn another_width_keeps_the_side_the_cursor_is_on() {
    let (mut app, _) = Review::new(&versions()).shown(900);
    app.press("Left");
    let went = app.focused().expect("a line").text();
    assert_eq!(went, WENT);
    app.resize(600, 400);
    app.settle();
    assert_eq!(app.focused().expect("a line").text(), WENT);
}

#[test]
fn the_same_view_again_draws_nothing() {
    let versions = versions();
    let view = || -> Element<Cmd> {
        // The app compared once, and its view says the same each time.
        diff_editor(&versions).accessible_name(Text::verbatim("Changes")).into_element()
    };
    let mut window = shown_in(Env::for_tests(), &view(), 600.0, 300.0);
    window.paint();
    window.show(&view().node);
    assert!(!window.needs_layout() && !window.needs_paint());
    assert!(!nodes(&mut window).is_empty());
}

#[test]
fn versions_of_nothing_and_of_the_same_show_without_a_change() {
    for (old, new) in [("", ""), ("one\n", "one\n")] {
        let versions = of_texts(old, new);
        let (mut app, told) = Review::new(&versions).shown(600);
        for keys in ["Down", "Up", "End", "Ctrl+A", "PageDown", "Space", "Enter"] {
            app.press(keys);
        }
        assert_eq!(told.take(), []);
        app.expect(Role::List, "Changes");
    }
}
