// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sides: their boxes, the lanes, what the reader is told of a line, and
//! the ruler.

use super::*;

const SIDES: &str = "moon-phases and harbor-search";

#[test]
fn a_press_on_a_box_ticks_its_line_and_another_takes_the_tick_away() {
    let (mut app, seen) = Joining::new(harbor()).shown(900);
    let at = box_of(&mut app, PHASE);
    click_at(&mut app, at);
    assert_eq!(seen.answer(TIDE), Some(Answer::Lines(vec![(Side::One, 1)])));
    assert!(app.find(Role::ListItem, &format!("{PHASE}, taken")).is_checked());
    assert!(!app.find(Role::ListItem, MOON).is_checked());
    click_at(&mut app, at);
    assert_eq!(seen.answer(TIDE), Some(Answer::Neither), "no line is ticked");
}

#[test]
fn a_drag_over_boxes_ticks_all_lines_on_its_way_at_once() {
    let (mut app, seen) = Joining::new(harbor()).shown(900);
    let (from, to) = (box_of(&mut app, MOON), box_of(&mut app, PHASE));
    app.press_at(from);
    app.drag_to(to);
    assert_eq!(seen.told(), [], "nothing is sent before the button is let go");
    app.release_at(to);
    assert_eq!(seen.answer(TIDE), Some(Answer::One));
    assert_eq!(seen.told().len(), 1);
}

#[test]
fn the_reader_ticks_a_line_and_goes_to_a_place_by_its_heading() {
    let (mut app, seen) = Joining::new(harbor()).shown(900);
    app.find(Role::ListItem, OWN).perform(Action::Default);
    assert_eq!(seen.answer(TIDE), Some(Answer::Other));
    app.resize(900, 1400);
    app.settle();
    app.find(Role::Heading, "Place 2 of 2 needs you").perform(Action::Default);
    assert_eq!(seen.at(), Some(LIMIT));
}

#[test]
fn the_whole_is_a_group_with_what_is_left_to_do() {
    let (mut app, _) = Joining::new(harbor()).shown(900);
    let group = app.find(Role::Group, "find.rs");
    assert_eq!(group.description(), "2 places need you, 0 to look over");
}

#[test]
fn a_side_that_the_app_gives_no_name_has_one_that_fits_in_every_sentence() {
    let (mut app, seen) =
        Joining::new(harbor()).dressed(|view| merge_editor(&view.draft, Do::Merge)).shown(900);
    app.expect(Role::List, "Side 1 and Side 2");
    app.expect(Role::ListItem, "Side 1, line 5, changed,     let moon = Moon::tonight();");
    app.expect(Role::Button, "Only Side 2 changed it. Change it");
    app.find(Role::List, "Side 1 and Side 2").perform(Action::Focus);
    let before = app.announcements().len();
    app.press("Ctrl+1");
    assert_eq!(seen.answer(TIDE), Some(Answer::One));
    assert_eq!(said(&mut app, before), ["Place 1: Side 1. 1 place needs you."]);
}

#[test]
fn where_there_is_no_room_for_two_a_place_shows_one_side_under_the_other() {
    let (mut app, _) = Joining::new(harbor()).shown(420);
    let [one, other] = [PHASE, OWN]
        .map(|line| app.find(Role::ListItem, line).place().expect("the line is in view"));
    assert_eq!(one[0], other[0], "in one lane");
    assert!(one[1] < other[1]);
}

#[test]
fn a_press_on_the_ruler_goes_to_the_place_there() {
    let (mut app, seen) = Joining::new(harbor()).shown(900);
    let [x, y, width, height] =
        app.find(Role::List, SIDES).place().expect("in view").map(f64::from);
    // The strip is at the right edge; the last place is near its end.
    let right = x + width - 6.0;
    for step in 0..40 {
        click_at(&mut app, (right, y + height - 2.0 - f64::from(step) * height / 40.0));
        if seen.at() != Some(TIDE) {
            break;
        }
    }
    assert_eq!(seen.at(), Some(LIMIT));
}
