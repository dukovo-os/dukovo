// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use input::abi::{KEY_A, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_RIGHT, KEY_TAB};
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::theme::{Scheme, Size};
use window_frame::{Rect, Zoom};

use super::*;
use crate::cards::golden::{dress_of, is_as_its_picture};
use crate::picture::Picture;
use crate::settings::Looks;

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
    marking.moved(at(253.0, 152.0));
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
    assert_eq!(key(KEY_RIGHT, false, true), Some(part(0, (266, 200, 500, 400))));
    assert_eq!(key(KEY_DOWN, false, false), Some(part(0, (266, 201, 500, 400))));
    assert_eq!(key(KEY_LEFT, true, true), Some(part(0, (266, 201, 484, 400))));
    for _ in 0..100 {
        key(KEY_RIGHT, false, true);
    }
    assert_eq!(key(KEY_RIGHT, true, false), Some(part(0, (516, 201, 484, 400))));
    for _ in 0..100 {
        key(KEY_LEFT, true, true);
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
    let count = Countdown::new(began, COUNTDOWN_SECONDS);
    assert_eq!(count.left(began), 5);
    for left in (1..=5).rev() {
        let due = count.due(left);
        assert_eq!(due, began + u64::from(6 - left) * SECOND_NS);
        assert_eq!((count.left(due - 1), count.left(due)), (left, left - 1));
    }
    assert_eq!(count.left(began + 60 * SECOND_NS), 0);
}

/// Drags in `marking` from one place to another with these keys held.
fn drag(marking: &mut Marking, from: (f64, f64), to: (f64, f64), holds: Holds) -> Does {
    marking.hold(holds);
    marking.pressed(at(from.0, from.1));
    marking.moved(at(to.0, to.1));
    marking.released(at(to.0, to.1))
}

const ALT: Holds = Holds { alt: true, shift: false };
const SHIFT: Holds = Holds { alt: false, shift: true };

#[test]
fn with_alt_the_part_stays_and_its_handles_pull_it_until_enter() {
    let mut marking = marking();
    let none = Holds::default();
    assert_eq!(drag(&mut marking, (400.0, 400.0), (600.0, 500.0), ALT), Does::Changed);
    assert_eq!(marking.lit(), Some(part(0, (400, 400, 200, 100))));
    // The corner at the right and the bottom, then the edge at the top.
    assert_eq!(drag(&mut marking, (602.0, 498.0), (640.0, 520.0), none), Does::Changed);
    assert_eq!(marking.lit(), Some(part(0, (400, 400, 240, 120))));
    drag(&mut marking, (520.0, 400.0), (900.0, 350.0), none);
    assert_eq!(marking.lit(), Some(part(0, (400, 350, 240, 170))));
    // In it a drag moves it, as far as the screen goes.
    drag(&mut marking, (450.0, 420.0), (460.0, 5000.0), none);
    assert_eq!(marking.lit(), Some(part(0, (410, 630, 240, 170))));
    // Past the edge across from it the part is on the other side.
    drag(&mut marking, (410.0, 715.0), (700.0, 715.0), none);
    assert_eq!(marking.lit(), Some(part(0, (650, 630, 50, 170))));
    // A press takes nothing, though a window were under it.
    assert_eq!(drag(&mut marking, (150.0, 150.0), (151.0, 150.0), none), Does::Nothing);
    let taken = marking.key(KEY_ENTER, false, false);
    assert_eq!(taken, Does::Takes(part(0, (650, 630, 50, 170))));
}

#[test]
fn shift_keeps_the_shape_the_part_had_and_makes_a_square_of_the_first() {
    let mut marking = marking();
    drag(&mut marking, (400.0, 400.0), (450.0, 480.0), Holds { alt: true, shift: true });
    assert_eq!(marking.lit(), Some(part(0, (400, 400, 80, 80))));
    drag(&mut marking, (480.0, 480.0), (600.0, 500.0), ALT);
    assert_eq!(marking.lit(), Some(part(0, (400, 400, 200, 100))));
    drag(&mut marking, (600.0, 500.0), (700.0, 510.0), SHIFT);
    assert_eq!(marking.lit(), Some(part(0, (400, 400, 300, 150))));
    drag(&mut marking, (400.0, 475.0), (500.0, 475.0), SHIFT);
    assert_eq!(marking.lit(), Some(part(0, (500, 400, 200, 100))));
    // No more than the screen has room for.
    drag(&mut marking, (700.0, 500.0), (5000.0, 5000.0), SHIFT);
    assert_eq!(marking.lit(), Some(part(0, (500, 400, 500, 250))));
}

#[test]
fn the_part_from_before_is_there_and_a_drag_beside_its_handles_takes_another() {
    let mut marking = marking();
    marking.with_part(0, Rect::new(100, 100, 400, 300));
    assert_eq!(marking.lit(), Some(part(0, (100, 100, 400, 300))));
    let taken = marking.key(KEY_ENTER, false, false);
    assert_eq!(taken, Does::Takes(part(0, (100, 100, 400, 300))));
    let taken = drag(&mut marking, (200.0, 200.0), (230.0, 240.0), Holds::default());
    assert_eq!(taken, Does::Takes(part(0, (200, 200, 30, 40))));
}

#[test]
fn a_frame_that_is_set_to_stay_waits_for_enter_without_alt() {
    let mut marking = marking();
    marking.have_parts_stay(true);
    let left = drag(&mut marking, (100.0, 100.0), (500.0, 400.0), Holds::default());
    assert_eq!(left, Does::Changed);
    assert_eq!(marking.key(KEY_ENTER, false, false), Does::Takes(part(0, (100, 100, 400, 300))));
}

#[test]
fn a_part_that_is_not_whole_on_its_screen_any_more_is_not_there() {
    let mut marking = marking();
    marking.with_part(0, Rect::new(900, 100, 400, 300));
    marking.with_part(7, Rect::new(0, 0, 10, 10));
    assert_eq!(marking.key(KEY_ENTER, false, false), Does::Takes(Thing::Screen(0)));
}

#[test]
fn c_copies_the_color_while_a_part_is_marked_and_no_app_waits_for_it() {
    use input::abi::KEY_C;

    let mut whole = marking();
    whole.moved(at(12.0, 700.0));
    assert_eq!(whole.key(KEY_C, false, false), Does::Copies);
    assert_eq!(whole.pointed(), (0, (12, 700), true));
    whole.moved(at(13.0, 700.0));
    assert_eq!(whole.pointed(), (0, (13, 700), false));
    whole.choose(Way::Window);
    assert_eq!(whole.key(KEY_C, false, false), Does::Nothing);
    let mut of_area = Marking::of_area(screens(), at(1.0, 700.0));
    assert_eq!(of_area.key(KEY_C, false, false), Does::Nothing);
}

#[test]
fn while_desktopd_draws_the_bar_nothing_of_it_is_windowd_s() {
    let mut marking = marking();
    marking.bar_is_elsewhere(true);
    assert_eq!(marking.way_at(at(150.0, 10.0)), None);
    assert_eq!(marking.key(KEY_TAB, false, false), Does::Nothing);
    marking.choose(Way::Screen);
    assert_eq!(marking.key(KEY_ENTER, false, false), Does::Takes(Thing::Screen(0)));
}

#[test]
fn the_box_with_the_pixels_has_room_for_all_its_words_at_every_size_of_text() {
    let size = (1000, 800);
    let sky: Vec<u8> = (0..size.0 * size.1)
        .flat_map(|at| [0xDD, 0xB2, 0x7F, 255].map(|channel| channel - (at % 7) as u8 * 4))
        .collect();
    let stills = [Picture::of_screen(Zoom::ONE, size, &sky)];
    let mut marking = marking();
    marking.moved(at(832.0, 500.0));
    for (picture, scheme, size) in [
        ("marking-pixels", Scheme::Dark, Size::Normal),
        ("marking-pixels-largest", Scheme::Dark, Size::Largest),
        ("marking-pixels-contrast", Scheme::HighContrast, Size::Normal),
    ] {
        let dress = dress_of(&Looks { scheme, size, ..Looks::default() });
        let large = look::draw_pointed(&dress, &marking, &stills).unwrap();
        let (face, letters) = (dress.theme.text.menu_face(), &dress.letters);
        let words = letters.width(face, "#DDDDDD  C copies");
        assert!(large.rect().w > words, "{picture}: {words} in {:?}", large.rect());
        is_as_its_picture(picture, (large.rect().w, large.rect().h), &large.pixels());
    }
}
