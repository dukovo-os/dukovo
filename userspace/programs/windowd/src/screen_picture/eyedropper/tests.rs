// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use input::abi::KEY_TAB;
use window_frame::Zoom;
use window_frame::theme::Scheme;

use super::*;
use crate::cards::golden::{dress, is_as_its_picture};
use crate::screen_picture::taking::lay;

const ASKER: Asker<'static> = Asker { name: "Paint", reason: "The ink of your pen" };

/// A place on the desktop.
fn place(x: f64, y: f64) -> Point<f64, Logical> {
    (x, y).into()
}

/// A screen of `size` pixels at `zoom` with its left edge at `left` of the
/// desktop. It has a hill under a sky, each pixel another than its neighbor.
fn still(left: i32, size: (i32, i32), zoom: Zoom) -> Still {
    let mut bytes = Vec::new();
    for y in 0..size.1 {
        for x in 0..size.0 {
            let speck = (x * 7 + y * 13) % 5 * 6;
            let hill = y * 3 > size.1 * 2 - (x % 160 - 80).abs();
            let [r, g, b] = if hill { [47, 107 + speck, 62] } else { [127 + speck, 178, 221] };
            bytes.extend([b as u8, g as u8, r as u8, 255]);
        }
    }
    let points = |pixels: i32| (f64::from(pixels) / zoom.number()) as i32;
    let area = Rectangle::new((left, 0).into(), (points(size.0), points(size.1)).into());
    Still { on: On { area, zoom, size }, picture: Picture::of_screen(zoom, size, &bytes) }
}

/// One on two screens side by side: 640 by 400 at one pixel to a point, and
/// 800 by 600 at two, which is 400 by 300 points. A window that hides its
/// contents lies at 100, 100 of the first, under one that does not.
fn eyedropper(at: Point<f64, Logical>) -> Eyedropper {
    let rect = |x: i32, y: i32, w: i32, h: i32| Rectangle::new((x, y).into(), (w, h).into());
    let stills =
        vec![still(0, (640, 400), Zoom::ONE), still(640, (800, 600), Zoom::of(2.0).unwrap())];
    let lies = vec![(rect(150, 100, 100, 100), false), (rect(100, 100, 100, 100), true)];
    let mut dropper = Eyedropper::new(&Dress::default(), ASKER, stills, lies, at);
    dropper.shows(0);
    dropper
}

#[test]
fn nothing_is_taken_before_it_shows_and_the_person_saw_it() {
    let mut dropper = eyedropper(place(10.0, 10.0));
    dropper.shown_ns = None;
    dropper.pressed(SEEN_NS * 9, place(10.0, 10.0));
    assert_eq!(dropper.released(place(10.0, 10.0)), Does::Nothing);
    dropper.shows(1000);
    dropper.shows(2000);
    assert_eq!(dropper.key(SEEN_NS, KEY_ENTER, false), Does::Nothing);
    dropper.pressed(SEEN_NS, place(10.0, 10.0));
    assert_eq!(dropper.released(place(10.0, 10.0)), Does::Nothing);
    assert!(matches!(dropper.key(SEEN_NS + 1000, KEY_ENTER, false), Does::Takes(_)));
}

#[test]
fn a_place_that_others_may_not_have_is_refused_and_one_before_it_is_not() {
    let mut dropper = eyedropper(place(120.0, 150.0));
    assert_eq!((dropper.color(), dropper.says()), (None, "Hidden".to_owned()));
    assert_eq!(dropper.key(SEEN_NS, KEY_SPACE, false), Does::Refuses);
    dropper.pressed(SEEN_NS, place(120.0, 150.0));
    assert_eq!(dropper.released(place(120.0, 150.0)), Does::Refuses);
    // The window in front covers a part of it.
    dropper.moved(place(160.0, 150.0));
    assert!(dropper.color().is_some());
}

#[test]
fn a_release_without_its_press_takes_nothing_and_a_drag_what_it_ends_on() {
    let mut dropper = eyedropper(place(10.0, 10.0));
    assert_eq!(dropper.released(place(12.0, 10.0)), Does::Changed);
    dropper.pressed(SEEN_NS, place(10.0, 10.0));
    assert_eq!(dropper.released(place(31.2, 20.9)), Does::Takes([139, 178, 221]));
}

#[test]
fn an_arrow_stays_on_its_screen_and_goes_a_pixel_of_it() {
    let mut dropper = eyedropper(place(640.0 + 399.9, 299.9));
    assert_eq!(dropper.at(), (1, (799, 599)));
    for key in [KEY_RIGHT, KEY_DOWN] {
        dropper.key(0, key, true);
    }
    assert_eq!(dropper.at(), (1, (799, 599)));
    let Does::Goes(to) = dropper.key(0, KEY_LEFT, false) else { panic!("it does not go") };
    assert_eq!(dropper.at(), (1, (798, 599)));
    assert_eq!((to.x, to.y), (640.0 + 399.25, 299.75));
    // The pointer that is put there is on the same pixel.
    assert_eq!(dropper.moved(to), Does::Nothing);
    dropper.moved(place(-50.0, 7000.0));
    assert_eq!(dropper.at().0, 1, "a place on no screen is the edge of the last");
    assert_eq!(dropper.key(SEEN_NS, KEY_TAB, false), Does::Nothing);
    assert_eq!(dropper.key(0, KEY_ESC, false), Does::Leaves);
}

#[test]
fn the_reader_says_a_color_by_its_name() {
    let dropper = eyedropper(place(10.0, 10.0));
    assert_eq!(dropper.says(), "Blue");
    assert_eq!(look::called([0xA9, 0xC8, 0xEE]), "Blue, light");
    assert_eq!(look::called([0x5A, 0x2D, 0x0C]), "Brown, dark");
    assert_eq!(look::called([255, 255, 255]), "White");
}

#[test]
fn a_program_with_no_reason_is_named_alone() {
    assert_eq!(look::wants(ASKER), "Paint wants a color: “The ink of your pen”");
    assert_eq!(look::wants(Asker { reason: "", ..ASKER }), "Paint wants a color");
}

/// The screen at place `on` as the person has it.
fn shown(dropper: &Eyedropper, on: usize) -> ((i32, i32), Vec<u8>) {
    let Still { on: On { size, .. }, picture } = &dropper.stills()[on];
    let mut bytes = picture.pixels();
    let boxes: Vec<&Picture> = dropper.drawn().boxes(on).collect();
    for over in boxes.into_iter().rev() {
        lay(&mut bytes, *size, over.rect(), &over.pixels());
    }
    (*size, bytes)
}

#[test]
fn the_eyedropper_is_as_its_pictures() {
    let rect = Rectangle::new((40, 80).into(), (200, 120).into());
    for (picture, scheme, zoom, at) in [
        ("eyedropper", Scheme::Dark, 1.0, (330.0, 240.0)),
        ("eyedropper-hidden", Scheme::Dark, 1.0, (120.0, 130.0)),
        ("eyedropper-corner", Scheme::Dark, 2.0, (476.0, 6.0)),
        ("eyedropper-contrast", Scheme::HighContrast, 1.0, (330.0, 240.0)),
    ] {
        let zoom = Zoom::of(zoom).unwrap();
        let size = (zoom.pixels(480), zoom.pixels(320));
        let stills = vec![still(0, size, zoom)];
        let at = place(at.0, at.1);
        let dropper = Eyedropper::new(&dress(scheme), ASKER, stills, vec![(rect, true)], at);
        let (size, bytes) = shown(&dropper, 0);
        is_as_its_picture(picture, size, &bytes);
    }
}
