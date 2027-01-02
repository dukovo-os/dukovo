// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lines that are ticked and chosen: with the pointer, the keys and the
//! reader, and that none of them gets past the app's refusal.

use super::*;
use crate::access::Action;

/// What ticking these lines sends.
fn take(old: &[usize], new: &[usize], on: bool) -> Do {
    let mut lines = VersionLines::new();
    for (side, of) in [(Side::Old, old), (Side::New, new)] {
        of.iter().for_each(|line| lines.add(side, *line..line + 1));
    }
    Do::Take(lines, on)
}

#[test]
fn a_press_on_a_box_ticks_its_line_and_another_takes_the_tick_away() {
    let (mut app, told) = Review::new(&versions()).shown(600);
    let at = box_of(&mut app, CAME);
    app.press_at(at);
    assert_eq!(told.take(), [], "nothing is sent before the button is let go");
    app.release_at(at);
    assert_eq!(told.take(), [take(&[], &[19], true)]);
    let taken = format!("{CAME}, taken");
    assert!(app.find(Role::ListItem, &taken).is_checked());
    app.press_at(at);
    app.release_at(at);
    assert_eq!(told.take(), [take(&[], &[19], false)]);
    assert!(!app.find(Role::ListItem, CAME).is_checked());
}

#[test]
fn a_drag_over_boxes_sends_one_command_for_all_the_changed_lines_on_its_way() {
    let (mut app, told) = Review::new(&versions()).shown(600);
    let (from, to) = (box_of(&mut app, WENT), box_of(&mut app, EXTRA));
    app.press_at(from);
    app.drag_to((from.0, f64::midpoint(from.1, to.1)));
    app.drag_to(to);
    assert_eq!(told.take(), []);
    app.release_at(to);
    assert_eq!(told.take(), [take(&[19], &[19, 21], true)]);
}

#[test]
fn a_drag_side_by_side_ticks_the_lines_of_its_side_alone() {
    let (mut app, told) = Review::new(&versions()).shown(900);
    let (from, to) = (box_of(&mut app, CAME), box_of(&mut app, EXTRA));
    app.press_at(from);
    app.release_at(to);
    assert_eq!(told.take(), [take(&[], &[19, 21], true)]);
}

#[test]
fn a_drag_that_the_pointer_leaves_ticks_nothing() {
    let (mut app, told) = Review::new(&versions()).shown(600);
    let at = box_of(&mut app, CAME);
    app.press_at(at);
    app.leave_at(at);
    app.release_at(at);
    assert_eq!(told.take(), []);
}

#[test]
fn space_ticks_the_line_and_with_shift_and_arrows_all_that_are_picked() {
    let (mut app, told) = Review::new(&versions()).shown(600);
    app.press("Space");
    assert_eq!(told.take(), [take(&[19], &[], true)], "the first change");
    app.press("Shift+Down Shift+Down Shift+Down Space");
    let all = take(&[19], &[19, 21], true);
    assert_eq!(told.take(), [all], "one of them had no tick");
    app.press("Space");
    assert_eq!(told.take(), [take(&[19], &[19, 21], false)]);
}

#[test]
fn space_on_a_line_that_did_not_change_says_so() {
    let (mut app, told) = Review::new(&versions()).shown(600);
    app.press("Up");
    let before = app.announcements().len();
    app.press("Space");
    assert_eq!(said(&mut app, before), ["These lines did not change."]);
    assert_eq!(told.take(), []);
}

#[test]
fn the_box_of_a_part_is_mixed_with_some_of_its_lines_and_ticks_them_all() {
    let (mut app, told) = Review::new(&versions()).dressed(with_all).shown(600);
    app.press("Space");
    told.take();
    let all = take(&[19], &[19, 21], true);
    app.click(Role::CheckBox, "part at 17");
    assert_eq!(told.take(), [all]);
    assert!(app.find(Role::CheckBox, "part at 17").is_checked());
    app.find(Role::CheckBox, "part at 17").perform(Action::Default);
    assert_eq!(told.take(), [take(&[19], &[19, 21], false)]);
    assert!(!app.find(Role::CheckBox, "part at 17").is_checked());
}

#[test]
fn the_reader_ticks_a_changed_line_and_chooses_another() {
    let (mut app, told) = Review::new(&versions()).dressed(with_all).shown(600);
    app.find(Role::ListItem, WENT).perform(Action::Default);
    assert_eq!(told.take(), [take(&[19], &[], true)]);
    app.find(Role::ListItem, "Line 21, line 21").perform(Action::Default);
    assert_eq!(told.take(), [Do::Choose(Side::New, 20..21)]);
}

/// The middle of the number of a line in the only lane, which is that of its
/// own side.
fn number_of(app: &mut TestApp, name: &str, side: Side) -> (f64, f64) {
    let [x, y, _, height] = place(app, name);
    let across = if side == Side::Old { 40.0 } else { 62.0 };
    (x + across, y + height / 2.0)
}

#[test]
fn a_press_on_a_number_and_a_drag_over_several_choose_lines() {
    let (mut app, told) = Review::new(&versions()).dressed(with_all).shown(600);
    let at = number_of(&mut app, WENT, Side::Old);
    app.press_at(at);
    app.release_at(at);
    assert_eq!(told.take(), [Do::Choose(Side::Old, 19..20)]);
    let (from, to) = (number_of(&mut app, CAME, Side::New), number_of(&mut app, EXTRA, Side::New));
    app.press_at(from);
    app.release_at(to);
    assert_eq!(told.take(), [Do::Choose(Side::New, 19..22)]);
}

#[test]
fn enter_chooses_the_lines_that_are_picked() {
    let (mut app, told) = Review::new(&versions()).dressed(with_all).shown(600);
    app.press("Down Shift+Down Shift+Down Enter");
    assert_eq!(told.take(), [Do::Choose(Side::New, 19..22)]);
}

/// One way to ask for something.
type Way<'a> = &'a dyn Fn(&mut TestApp);

#[test]
fn what_cannot_be_done_is_sent_by_no_way_and_says_why() {
    let (mut app, told) = Review::new(&versions()).dressed(with_all).locked().shown(600);
    assert_eq!(app.find(Role::ListItem, WENT).reason(), "The review is over");
    let (line, number) = (box_of(&mut app, WENT), number_of(&mut app, WENT, Side::Old));
    let ways: [(&str, Way<'_>); 8] = [
        ("a press on a box", &|app| {
            app.press_at(line);
            app.release_at(line);
        }),
        ("a press on a number", &|app| {
            app.press_at(number);
            app.release_at(number);
        }),
        ("the box of a part", &|app| app.click(Role::CheckBox, "part at 17")),
        ("the command of a part", &|app| {
            press_in(app, Role::Heading, "part at 17", "Discard…");
        }),
        ("Space", &|app| app.press("F7 Shift+F7 Space")),
        ("Enter", &|app| app.press("Enter")),
        ("Space on a heading", &|app| app.press("Ctrl+Home Space")),
        ("past the end", &|app| app.press("F7 F7 F7 F7")),
    ];
    for (way, run) in ways {
        let before = app.announcements().len();
        run(&mut app);
        assert_eq!(told.take(), [], "{way}");
        assert!(said(&mut app, before).contains(&"The review is over".to_owned()), "{way}");
    }
}

#[test]
fn a_drag_ends_when_its_rows_become_others() {
    let (mut app, told) = Review::new(&versions()).shown(900);
    let at = box_of(&mut app, EXTRA);
    app.press_at(at);
    // One column holds other lines in the rows that the drag went over.
    app.resize(600, 400);
    app.settle();
    app.release_at(at);
    assert_eq!(told.take(), []);
}

/// So many parts that no view asks about the commands of all.
#[test]
fn a_command_of_one_of_many_parts_is_refused_when_it_is_pressed() {
    let old: Vec<String> = (0..6000).map(|line| format!("line {line}")).collect();
    let new: Vec<String> = (old.iter().enumerate())
        .map(|(at, line)| if at % 10 == 5 { format!("other {at}") } else { line.clone() })
        .collect();
    let versions = compared(&old, &new);
    assert!(versions.parts().len() > super::super::ASKED_AHEAD);
    let (mut app, told) = Review::new(&versions).dressed(with_all).locked().shown(600);
    let before = app.announcements().len();
    press_in(&mut app, Role::Heading, "part at 3", "Discard…");
    assert_eq!(told.take(), []);
    assert_eq!(said(&mut app, before), ["The review is over"]);
}

#[test]
fn a_heading_shows_when_its_command_cannot_run_any_more() {
    let (mut app, _) = Review::new(&versions()).dressed(with_all).shown(600);
    let can = |app: &mut TestApp| {
        app.within(Role::Heading, "part at 17").find(Role::Button, "Discard…").is_enabled()
    };
    assert!(can(&mut app));
    app.run(Do::KeepAll);
    assert!(!can(&mut app));
}
