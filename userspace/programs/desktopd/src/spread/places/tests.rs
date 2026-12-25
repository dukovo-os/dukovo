// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

/// Numbers that look random and are the same in every run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: u64) -> u64 {
        // The multiplier and increment of Knuth's MMIX generator.
        self.0 =
            self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % limit
    }

    fn between(&mut self, least: u64, most: u64) -> f64 {
        (least + self.below(most - least + 1)) as f64
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect::new(Point::new(x, y), Size::new(width, height))
}

fn shape(id: u64, x: f64, y: f64, width: f64, height: f64) -> Shape {
    Shape { id, place: rect(x, y, width, height) }
}

/// A room from 640x400 to 3840x2100 and 1 to 60 windows in it and around it.
fn case(seed: u64) -> (Rect, Vec<Shape>) {
    let mut numbers = Numbers(seed);
    let room = rect(
        numbers.between(0, 48),
        numbers.between(0, 96),
        numbers.between(640, 3840),
        numbers.between(400, 2100),
    );
    let count = 1 + numbers.below(60);
    let windows = (0..count)
        .map(|id| {
            let (width, height) = (numbers.between(1, 4000), numbers.between(1, 2400));
            let (x, y) = (numbers.between(0, 3840), numbers.between(0, 2100));
            shape(id, x, y, width, height)
        })
        .collect();
    (room, windows)
}

/// The window and the label under it.
fn with_label(place: Rect) -> Rect {
    rect(place.left(), place.top(), place.width(), place.height() + LABEL)
}

fn assert_fits(room: Rect, windows: &[Shape], seed: u64) {
    let places = places(room, windows);
    assert_eq!(places.len(), windows.len(), "seed {seed}");
    for (at, place) in places.iter().enumerate() {
        assert!(place.width() > 0.0 && place.height() > 0.0, "seed {seed}: {place:?}");
        let whole = with_label(*place);
        assert!(within(room, &whole), "seed {seed}: {whole:?} leaves {room:?}");
        for other in &places[at + 1..] {
            let (across, down) = overlap(&whole, &with_label(*other));
            assert!(across <= 1e-3 || down <= 1e-3, "seed {seed}: {place:?} is on {other:?}");
        }
    }
}

#[test]
fn no_window_covers_another_or_leaves_the_room() {
    for seed in 0..3000 {
        let (room, windows) = case(seed);
        assert_fits(room, &windows, seed);
    }
}

#[test]
fn a_few_windows_never_cover_one_another_however_they_lie() {
    for seed in 0..3000 {
        let (room, mut windows) = case(seed);
        windows.truncate(1 + seed as usize % PUSHED_MOST);
        // Piled on one place, which is the hardest to push apart.
        if seed % 2 == 0 {
            windows.iter_mut().for_each(|w| w.place.origin = Point::new(100.0, 100.0));
        }
        assert_fits(room, &windows, seed);
    }
}

#[test]
fn the_same_windows_get_the_same_places_in_any_order() {
    for seed in 0..500 {
        let (room, windows) = case(seed);
        let first = places(room, &windows);
        let mut reversed = windows.clone();
        reversed.reverse();
        let mut second = places(room, &reversed);
        second.reverse();
        assert_eq!(first, second, "seed {seed}");
    }
}

#[test]
fn windows_that_are_apart_stay_where_they_are() {
    let room = rect(0.0, 0.0, 1200.0, 800.0);
    let windows = [shape(1, 40.0, 100.0, 400.0, 300.0), shape(2, 700.0, 100.0, 400.0, 300.0)];
    let places = places(room, &windows);
    // The label under them shifts the middle of the box by half its height.
    assert_eq!(places[0], rect(40.0, 84.0, 400.0, 300.0));
    assert_eq!(places[1], rect(700.0, 84.0, 400.0, 300.0));
}

#[test]
fn many_windows_lie_in_rows_from_left_to_right_and_top_to_bottom() {
    let room = rect(0.0, 0.0, 1200.0, 700.0);
    let windows: Vec<Shape> = (0..13u64)
        .map(|id| shape(id, (12 - id) as f64 * 10.0, (id / 5) as f64 * 100.0, 300.0, 200.0))
        .collect();
    let places = places(room, &windows);
    let mut tops: Vec<i64> = places.iter().map(|p| p.top() as i64).collect();
    tops.sort_unstable();
    tops.dedup();
    assert!(tops.len() > 1 && tops.len() < 13, "{tops:?}");
    // The first five were highest, the last of them leftmost.
    assert!(places[4].left() < places[0].left());
    assert!(places[0].top() <= places[12].top());
}

#[test]
fn an_arrow_goes_to_the_nearest_window_that_way() {
    let places = [
        rect(0.0, 0.0, 100.0, 100.0),
        rect(200.0, 0.0, 100.0, 100.0),
        rect(400.0, 0.0, 100.0, 100.0),
        rect(0.0, 300.0, 100.0, 100.0),
        rect(210.0, 300.0, 100.0, 100.0),
    ];
    assert_eq!(next(&places, 0, Direction::Right), Some(1));
    assert_eq!(next(&places, 2, Direction::Left), Some(1));
    assert_eq!(next(&places, 1, Direction::Down), Some(4));
    assert_eq!(next(&places, 3, Direction::Up), Some(0));
    assert_eq!(next(&places, 0, Direction::Left), None);
    assert_eq!(next(&places, 0, Direction::Up), None);
    assert_eq!(next(&places, 9, Direction::Up), None);
}

#[test]
fn two_windows_that_overlap_lie_side_by_side_rather_than_small() {
    let windows = [shape(1, 100.0, 100.0, 900.0, 600.0), shape(2, 140.0, 130.0, 900.0, 600.0)];
    let places = places(rect(0.0, 0.0, 1280.0, 760.0), &windows);
    assert!(places.iter().all(|place| place.width() / 900.0 > 0.5), "{places:?}");
    assert!(places[0].right() <= places[1].left(), "{places:?}");
}
