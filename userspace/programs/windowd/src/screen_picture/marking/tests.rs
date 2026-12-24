// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use input::abi::{KEY_A, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_RIGHT, KEY_TAB};
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::{Rect, Zoom};

use super::*;

/// Two screens side by side: 1000 by 800 at one pixel to a point, and 1600
/// by 1200 at two, which is 800 by 600 points. Each has a bar in its top
/// left corner whose ways are 100 pixels wide.
fn screens() -> Vec<Screen> {
    let bar = Bar {
        around: Rect::new(0, 0, 500, 40),
        ways: core::array::from_fn(|at| Rect::new(at as i32 * 100, 0, 100, 40)),
    };
    let area = |x: i32, w: i32, h: i32| Rectangle::new((x, 0).into(), (w, h).into());
    vec![
        Screen { area: area(0, 1000, 800), zoom: Zoom::ONE, size: (1000, 800), bar },
        Screen {
            area: area(1000, 800, 600),
            zoom: Zoom::of(2.0).unwrap(),
            size: (1600, 1200),
            bar,
        },
    ]
}

fn at(x: f64, y: f64) -> Point<f64, Logical> {
    (x, y).into()
}

/// A marking on both screens with a window in front of another, and the
/// pointer beside them.
fn marking() -> Marking {
    let seen = |x: i32, title: &str| Seen {
        frame: Rectangle::new((x, 100).into(), (200, 200).into()),
        title: title.to_owned(),
        covered: title == "Back",
    };
    Marking::new(screens(), vec![seen(100, "Front"), seen(200, "Back")], at(900.0, 700.0))
}

fn part(screen: usize, rect: (i32, i32, i32, i32)) -> Thing {
    Thing::Part(screen, Rect::new(rect.0, rect.1, rect.2, rect.3))
}

#[test]
fn a_drag_takes_the_part_between_its_ends_whichever_way_it_goes() {
    for (from, to) in [((50.0, 400.0), (520.0, 692.0)), ((520.0, 692.0), (50.0, 400.0))] {
        let mut marking = marking();
        assert_eq!(marking.pressed(at(from.0, from.1)), Does::Nothing);
        assert_eq!(marking.moved(at(to.0, to.1)), Does::Changed);
        assert_eq!(marking.lit(), Some(part(0, (50, 400, 470, 292))));
        assert_eq!(
            marking.says(),
            "A part, 470 by 292 pixels, 50 from the left and 400 from the top"
        );
        let taken = marking.released(at(to.0, to.1));
        assert_eq!(taken, Does::Takes(part(0, (50, 400, 470, 292))));
    }
}

#[test]
fn a_drag_past_the_edges_ends_at_them_on_the_screen_it_began_on() {
    let mut marking = marking();
    marking.pressed(at(900.0, 700.0));
    // The other screen, and below both.
    marking.moved(at(1500.0, 5000.0));
    assert_eq!(marking.on(), 0);
    assert_eq!(marking.lit(), Some(part(0, (900, 700, 100, 100))));
    let taken = marking.released(at(-40.0, -40.0));
    assert_eq!(taken, Does::Takes(part(0, (0, 0, 900, 700))));
}

#[test]
fn a_part_is_counted_in_the_pixels_of_its_own_screen() {
    let mut marking = marking();
    marking.pressed(at(1100.0, 100.5));
    let taken = marking.released(at(1200.0, 200.0));
    assert_eq!(taken, Does::Takes(part(1, (200, 201, 200, 199))));
}

#[test]
fn a_drag_that_ends_where_it_began_takes_nothing_and_the_marking_goes_on() {
    let mut marking = marking();
    marking.pressed(at(150.0, 150.0));
    marking.moved(at(300.0, 300.0));
    assert_eq!(marking.released(at(150.0, 150.0)), Does::Changed);
    // What is under the pointer is lit again.
    marking.moved(at(151.0, 150.0));
    assert_eq!(marking.lit(), Some(Thing::Window(0)));
}

#[test]
fn a_press_takes_the_window_in_front_under_the_pointer_though_the_hand_shakes() {
    let mut marking = marking();
    assert_eq!(marking.moved(at(250.0, 150.0)), Does::Changed);
    assert_eq!(marking.lit(), Some(Thing::Window(0)));
    assert_eq!(marking.says(), "The window Front");
    marking.pressed(at(250.0, 150.0));
    assert_eq!(marking.moved(at(253.0, 152.0)), Does::Nothing);
    assert_eq!(marking.released(at(253.0, 152.0)), Does::Takes(Thing::Window(0)));
    marking.pressed(at(350.0, 150.0));
    assert_eq!(marking.released(at(350.0, 150.0)), Does::Takes(Thing::Window(1)));
    // Beside the windows there is nothing to take.
    marking.pressed(at(700.0, 700.0));
    assert_eq!(marking.released(at(700.0, 700.0)), Does::Nothing);
    // A button that went down before the marking began is none of its own.
    assert_eq!(marking.released(at(150.0, 150.0)), Does::Nothing);
}

#[test]
fn enter_takes_the_screen_the_pointer_is_on_and_escape_leaves() {
    let mut marking = marking();
    let enter = |marking: &mut Marking| marking.key(KEY_ENTER, false, false);
    assert_eq!(enter(&mut marking), Does::Takes(Thing::Screen(0)));
    // Though a window there is lit.
    marking.moved(at(150.0, 150.0));
    assert_eq!(enter(&mut marking), Does::Takes(Thing::Screen(0)));
    marking.moved(at(1100.0, 300.0));
    assert_eq!(enter(&mut marking), Does::Takes(Thing::Screen(1)));
    assert_eq!(marking.key(KEY_A, false, false), Does::Nothing);
    assert_eq!(marking.key(KEY_ESC, false, false), Does::Leaves);
}

#[test]
fn the_arrows_mark_a_part_and_shift_with_them_its_size() {
    let mut marking = marking();
    let mut key = |code: u16, shift: bool, ctrl: bool| {
        marking.key(code, shift, ctrl);
        marking.lit()
    };
    // The middle of the screen first.
    assert_eq!(key(KEY_RIGHT, false, false), Some(part(0, (250, 200, 500, 400))));
    assert_eq!(key(KEY_RIGHT, false, false), Some(part(0, (266, 200, 500, 400))));
    assert_eq!(key(KEY_DOWN, false, true), Some(part(0, (266, 201, 500, 400))));
    assert_eq!(key(KEY_LEFT, true, false), Some(part(0, (266, 201, 484, 400))));
    for _ in 0..100 {
        key(KEY_RIGHT, false, false);
    }
    assert_eq!(key(KEY_RIGHT, true, false), Some(part(0, (516, 201, 484, 400))));
    for _ in 0..100 {
        key(KEY_LEFT, true, false);
    }
    // A part never gets smaller than a pixel.
    assert_eq!(key(KEY_LEFT, true, false), Some(part(0, (516, 201, 1, 400))));
    let taken = marking.key(KEY_ENTER, false, false);
    assert_eq!(taken, Does::Takes(part(0, (516, 201, 1, 400))));
}

#[test]
fn tab_goes_along_the_bar_and_enter_does_what_is_chosen_there() {
    let mut marking = marking();
    let tab = |marking: &mut Marking, back: bool| marking.key(KEY_TAB, back, false);
    tab(&mut marking, false);
    assert_eq!((marking.way(), marking.lit()), (Way::Window, None));
    assert_eq!(marking.key(KEY_ENTER, false, false), Does::Nothing);
    for window in [0, 1, 0] {
        marking.key(KEY_RIGHT, false, false);
        assert_eq!(marking.lit(), Some(Thing::Window(window)));
    }
    assert_eq!(marking.key(KEY_ENTER, false, false), Does::Takes(Thing::Window(0)));
    tab(&mut marking, false);
    assert_eq!(marking.says(), "The whole screen 1 of 2");
    marking.key(KEY_LEFT, false, false);
    assert_eq!(marking.key(KEY_ENTER, false, false), Does::Takes(Thing::Screen(1)));
    tab(&mut marking, false);
    assert_eq!(marking.key(KEY_ENTER, false, false), Does::Later);
    tab(&mut marking, false);
    assert_eq!(marking.key(KEY_ENTER, false, false), Does::Leaves);
    tab(&mut marking, false);
    tab(&mut marking, true);
    assert_eq!(marking.way(), Way::Leave);
}

#[test]
fn a_press_on_the_bar_chooses_there_and_takes_no_window_under_it() {
    let mut marking = marking();
    let press = |marking: &mut Marking, x: f64| marking.pressed(at(x, 10.0));
    assert_eq!(press(&mut marking, 150.0), Does::Changed);
    assert_eq!(marking.way(), Way::Window);
    // The release belongs to that press.
    assert_eq!(marking.released(at(150.0, 10.0)), Does::Nothing);
    assert_eq!(press(&mut marking, 250.0), Does::Takes(Thing::Screen(0)));
    assert_eq!(press(&mut marking, 350.0), Does::Later);
    assert_eq!(press(&mut marking, 450.0), Does::Leaves);
    // The other screen's bar shows while the pointer is there.
    assert_eq!(press(&mut marking, 1220.0), Does::Leaves);
}

#[test]
fn a_drag_marks_no_part_while_a_window_is_chosen() {
    let mut marking = marking();
    marking.key(KEY_TAB, false, false);
    marking.pressed(at(700.0, 700.0));
    marking.moved(at(150.0, 150.0));
    assert_eq!(marking.released(at(150.0, 150.0)), Does::Takes(Thing::Window(0)));
}

#[test]
fn the_count_goes_down_by_whole_seconds_and_is_over_after_five() {
    let began = 7 * SECOND_NS + 250;
    let count = Countdown::new(began);
    assert_eq!(count.left(began), 5);
    for left in (1..=5).rev() {
        let due = count.due(left);
        assert_eq!(due, began + u64::from(6 - left) * SECOND_NS);
        assert_eq!((count.left(due - 1), count.left(due)), (left, left - 1));
    }
    assert_eq!(count.left(began + 60 * SECOND_NS), 0);
}
