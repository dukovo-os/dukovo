// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

fn mode(width: u32, height: u32, refresh_mhz: u32, preferred: bool) -> Mode {
    Mode { width, height, refresh_mhz, preferred }
}

fn screen(key: &str, known_as: &str, width: u32, height: u32) -> Screen {
    Screen {
        key: key.to_owned(),
        known_as: known_as.to_owned(),
        modes: vec![mode(width, height, 60_000, true), mode(800, 600, 75_000, false)],
        mode: Some(mode(width, height, 60_000, true)),
        ..Screen::default()
    }
}

fn two() -> [Screen; 2] {
    [screen("a/0", "EXM One", 1920, 1080), screen("a/1", "EXM Two", 2560, 1440)]
}

fn rect(x: i32, y: i32, width: i32, height: i32) -> Area {
    Area { x, y, width, height }
}

#[test]
fn a_screen_shows_what_is_set_and_else_what_is_so_now() {
    let screens = two();
    let entries = json!({
        "EXM One": {"scale": 2, "turn": 90, "mode": "800x600"},
        "a/0": {"turn": 0, "scale": 1.1},
        "EXM Two": {"mode": "123x45"},
    });
    let placed = placed(&screens, &entries, &[]);
    let one = &placed[0];
    assert_eq!((one.scale, one.turn), (2.0, Turn::None));
    assert_eq!(one.mode, Some(mode(800, 600, 75_000, false)));
    assert_eq!(one.area, rect(0, 0, 400, 300));
    // A mode that the screen has not is as none was set.
    assert_eq!(placed[1].mode.map(|mode| mode.width), Some(2560));
    assert_eq!(placed[1].area, rect(400, 0, 2560, 1440));
}

#[test]
fn a_screen_that_is_not_used_stands_apart_and_one_is_always_used() {
    let screens = two();
    let off = json!({"a/0": {"use": false}});
    let one = placed(&screens, &off, &[]);
    assert!(!one[0].used && one[1].used);
    assert_eq!((one[1].area.x, one[0].area.x), (0, 3040));
    let both = json!({"a/0": {"use": false}, "a/1": {"use": false}});
    assert!(placed(&screens, &both, &[]).iter().all(|placed| placed.used));
}

#[test]
fn the_main_screen_is_the_one_named_by_its_name_or_the_largest() {
    let placed = placed(&two(), &Value::Null, &[]);
    assert_eq!(main_screen(&placed, &json!("a/0")), Some(0));
    assert_eq!(main_screen(&placed, &Value::Null), Some(1));
    // The desktop knows no screen there by its monitor.
    assert_eq!(main_screen(&placed, &json!("EXM One")), Some(1));
    let twins = [screen("a/0", "", 800, 600), screen("a/1", "", 800, 600)];
    assert_eq!(main_screen(&super::placed(&twins, &Value::Null, &[]), &Value::Null), Some(0));
}

#[test]
fn an_entry_is_written_where_the_window_server_would() {
    let placed = placed(&two(), &Value::Null, &[]);
    let with = |entries| with_entry(entries, &placed, 0, "scale", &json!(1.5));
    assert_eq!(with(Value::Null), json!({"EXM One": {"scale": 1.5}}));
    let by_name = json!({"a/0": {"scale": 2}});
    assert_eq!(with(by_name), json!({"a/0": {"scale": 1.5}}));
    let other_key = json!({"a/0": {"turn": 90}});
    assert_eq!(with(other_key), json!({"a/0": {"turn": 90}, "EXM One": {"scale": 1.5}}));
}

#[test]
fn two_monitors_of_one_model_are_written_by_their_names() {
    let twins = [screen("a/0", "EXM One", 800, 600), screen("a/1", "EXM One", 800, 600)];
    let placed = placed(&twins, &Value::Null, &[]);
    let entries = with_entry(Value::Null, &placed, 1, "use", &json!(false));
    assert_eq!(entries, json!({"a/1": {"use": false}}));
    let layouts =
        with_layout(&Value::Null, &Value::Null, &placed, &[placed[0].area, rect(0, 600, 800, 600)]);
    assert_eq!(layouts, json!([{"screens": {"a/0": [0, 0], "a/1": [0, 600]}}]));
}

#[test]
fn a_drag_writes_one_layout_for_exactly_the_screens_in_use() {
    let screens = [two()[0].clone(), two()[1].clone(), screen("a/2", "EXM Off", 800, 600)];
    let placed = placed(&screens, &json!({"a/2": {"use": false}}), &[]);
    let had = json!([
        {"screens": {"a/0": [0, 0], "a/1": [1920, 0]}},
        {"screens": {"a/0": [0, 0]}},
    ]);
    let areas = [rect(2560, -10, 1920, 1080), rect(0, -10, 2560, 1440)];
    let layouts = with_layout(&had, &Value::Null, &placed, &areas);
    let mine = json!({"screens": {"EXM One": [2560, 0], "EXM Two": [0, 0]}});
    assert_eq!(layouts, json!([{"screens": {"a/0": [0, 0]}}, mine]));
    // The system's layout for these screens is passed over by the same
    // keys.
    let built = json!([{"screens": {"a/0": [0, 0], "EXM Two": [1920, 0]}}]);
    let layouts = with_layout(&Value::Null, &built, &placed, &areas);
    assert_eq!(layouts, json!([{"screens": {"a/0": [2560, 0], "EXM Two": [0, 0]}}]));
}

#[test]
fn the_places_written_are_the_places_shown() {
    let screens = two();
    let first = placed(&screens, &Value::Null, &[]);
    let areas = [rect(2560, 100, 1920, 1080), rect(0, 0, 2560, 1440)];
    let written = with_layout(&Value::Null, &Value::Null, &first, &areas);
    let again = placed(&screens, &Value::Null, &layouts_of([&written]));
    assert_eq!(again.iter().map(|placed| placed.area).collect::<Vec<_>>(), areas);
}

#[test]
fn a_dragged_screen_touches_another_and_overlaps_none() {
    let others = [rect(0, 0, 1000, 800)];
    let at = |x, y| snapped(&others, rect(x, y, 500, 400), 30).unwrap();
    // Over the other it goes to the nearest side.
    assert_eq!(at(900, 200), rect(1000, 200, 500, 400));
    assert_eq!(at(100, 700), rect(100, 800, 500, 400));
    // Far off it comes back, and keeps some of the edge in common.
    assert_eq!(at(3000, 700), rect(1000, 700, 500, 400));
    let corner = at(3000, 3000);
    assert_eq!(screens::check(&[others[0], corner]), Ok(()), "{corner:?}");
    // An edge near another's is put in line with it.
    assert_eq!(at(1100, 20), rect(1000, 0, 500, 400));
    assert_eq!(at(-600, 410), rect(-500, 400, 500, 400));
}

#[test]
fn of_three_screens_none_is_left_alone_by_a_drag() {
    // The one in the middle goes to an end: the two left must still meet
    // through it.
    let others = [rect(0, 0, 800, 600), rect(1600, 0, 800, 600)];
    let moving = rect(3000, 0, 800, 600);
    assert_eq!(snapped(&others, moving, 0), Some(rect(800, 0, 800, 600)));
}

#[test]
fn an_arrow_puts_the_screen_at_that_side() {
    let areas = [rect(0, 0, 1000, 800), rect(1000, 0, 500, 400)];
    let to = |way| stepped(&areas, 1, way).map(|all| cornered(&all)[1]);
    let at = |x, y| {
        let all = [areas[0], rect(x, y, 500, 400)];
        Some(cornered(&all)[1])
    };
    assert_eq!(to(Side::Left), at(-500, 0));
    assert_eq!(to(Side::Below), at(0, 800));
    assert_eq!(to(Side::Above), at(0, -400));
    assert_eq!(to(Side::Right), None);
}

/// Three screens of one size in a row, in the order of `numbers`.
fn row(numbers: [usize; 3]) -> Vec<Area> {
    let mut areas = vec![Area::default(); 3];
    for (place, number) in (0..).zip(numbers) {
        areas[number - 1] = rect(place * 800, 0, 800, 600);
    }
    areas
}

#[test]
fn the_screen_in_the_middle_goes_to_an_end_with_one_drag_or_one_key() {
    let start = row([1, 2, 3]);
    let to = |all: Option<Vec<Area>>| cornered(&all.unwrap());
    let right_of_all = rect(2500, 10, 800, 600);
    assert_eq!(to(dropped(&start, 1, right_of_all, 30)), row([1, 3, 2]));
    let left_of_all = rect(-900, 0, 800, 600);
    assert_eq!(to(dropped(&start, 1, left_of_all, 30)), row([2, 1, 3]));
    assert_eq!(to(stepped(&start, 1, Side::Right)), row([1, 3, 2]));
    assert_eq!(to(stepped(&start, 1, Side::Left)), row([2, 1, 3]));
    assert_eq!(stepped(&start, 2, Side::Right), None);
    assert_eq!(stepped(&start, 0, Side::Left), None);
}

#[test]
fn a_screen_dropped_between_two_moves_them_apart() {
    let start = row([1, 2, 3]);
    let to = |all: Option<Vec<Area>>| cornered(&all.unwrap());
    // On the half of the second that is nearer the first.
    let between = rect(700, 0, 800, 600);
    assert_eq!(to(dropped(&start, 2, between, 30)), row([1, 3, 2]));
    assert_eq!(to(stepped(&start, 2, Side::Left)), row([1, 3, 2]));
    // Where it stood, it stays.
    let barely = rect(1590, 5, 800, 600);
    assert_eq!(to(dropped(&start, 2, barely, 30)), start);
    let barely = rect(810, 0, 800, 600);
    assert_eq!(to(dropped(&start, 1, barely, 30)), start);
}

#[test]
fn screens_that_a_screen_no_longer_reaches_close_up() {
    let apart = [rect(0, 0, 800, 600), rect(1600, 0, 800, 600)];
    assert_eq!(joined(&apart), [apart[0], rect(800, 0, 800, 600)]);
    let together = [rect(0, 0, 800, 600), rect(800, 100, 800, 600)];
    assert_eq!(joined(&together), together);
}

#[test]
fn where_a_screen_stands_is_said_by_the_one_it_touches() {
    let mut placed = placed(&two(), &Value::Null, &[]);
    assert_eq!(beside(&placed, 1), Some((Side::Right, 0)));
    assert_eq!(beside(&placed, 0), Some((Side::Left, 1)));
    placed[1].area = rect(0, -1440, 2560, 1440);
    assert_eq!(beside(&placed, 1), Some((Side::Above, 0)));
    assert_eq!(beside(&placed, 0), Some((Side::Below, 1)));
    placed[1].used = false;
    assert_eq!(beside(&placed, 0), None);
}
