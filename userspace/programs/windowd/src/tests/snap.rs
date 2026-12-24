// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows snapped to the sides of a screen and to their parts
//! (ADR 0727), by the keys and by the pointer.

use display_pattern::pattern;
use input::abi::{
    BTN_LEFT, KEY_A, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_LEFTALT, KEY_LEFTMETA,
    KEY_LEFTSHIFT, KEY_RIGHT, KEY_SPACE, KEY_TAB, KEY_UP,
};
use window_frame::letters::Fixed;
use window_frame::picker::{self, Menu, Numbers, Part, Placed};
use window_frame::tiles::{self, Face, Grid};
use window_frame::{Bar, Button, Canvas, Layout, Rect, Shape, Theme};
use window_test::Heard;

use super::laid::settings;
use super::screens::pixel;
use super::window_menu::menu_of;
use super::{Program, World, framed, middle};
use crate::screens::BACKGROUND;
use crate::window_menu::LAYOUTS;
use crate::windows;

/// The size a window's program is asked to draw for a frame's box of
/// `frame`, and where its own pixels begin in the box.
pub(super) fn inside((width, height): (i32, i32)) -> ((u32, u32), (i32, i32)) {
    // A frame's sides and its title bar are the same around any size.
    let layout = Layout::of(&Theme::basic(), (100, 100), Shape::Normal, Bar::Full, None);
    let (sides, rows) = (layout.frame.w - 100, layout.frame.h - 100);
    (((width - sides) as u32, (height - rows) as u32), (layout.surface.x, layout.surface.y))
}

/// Presses Super with `arrow`, has `program` draw its window as it is
/// asked to with the pattern of `seed`, and returns the size drawn.
pub(super) fn arrow(world: &mut World, program: &Program, arrow: u16, seed: u32) -> (u32, u32) {
    world.key(KEY_LEFTMETA, true);
    world.tap(arrow);
    world.key(KEY_LEFTMETA, false);
    let (size, _) = world.follow(program, (320, 200), seed);
    world.settle();
    size
}

/// Presses Super with `arrow`, for a window that is then of the size
/// it was: its program is asked for nothing it draws anew.
fn arrow_alone(world: &mut World, arrow: u16) {
    world.key(KEY_LEFTMETA, true);
    world.tap(arrow);
    world.key(KEY_LEFTMETA, false);
    world.settle();
}

/// Fails unless the first screen shows a window that fills `zone`,
/// its corner and its size, with the pattern of `seed`, and `size` is
/// what its program drew for that.
pub(super) fn fills(
    world: &mut World,
    zone: ((i32, i32), (i32, i32)),
    size: (u32, u32),
    seed: u32,
) {
    let (corner, frame) = zone;
    let (asked, within) = inside(frame);
    assert_eq!(size, asked);
    let (left, top) = ((corner.0 + within.0) as u32, (corner.1 + within.1) as u32);
    assert_eq!(world.colour(left, top), pattern::colour(seed, 0, 0));
    let (right, bottom) = (left + size.0 - 1, top + size.1 - 1);
    assert_eq!(world.colour(right, bottom), pattern::colour(seed, size.0 - 1, size.1 - 1));
}

#[test]
fn super_with_left_and_right_snaps_a_window_to_that_side() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 5);
    let size = arrow(&mut world, &program, KEY_LEFT, 6);
    fills(&mut world, ((0, 0), (512, 768)), size, 6);
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left + 300, top + 100), BACKGROUND);
    arrow_alone(&mut world, KEY_RIGHT);
    fills(&mut world, ((512, 0), (512, 768)), size, 6);
    assert_eq!(world.colour(100, 300), BACKGROUND);
}

#[test]
fn up_and_down_go_through_a_side_s_parts_and_down_from_the_bottom_restores() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 5);
    let size = arrow(&mut world, &program, KEY_RIGHT, 6);
    fills(&mut world, ((512, 0), (512, 768)), size, 6);
    let size = arrow(&mut world, &program, KEY_UP, 7);
    fills(&mut world, ((512, 0), (512, 384)), size, 7);
    assert_eq!(world.colour(700, 500), BACKGROUND);
    arrow_alone(&mut world, KEY_LEFT);
    fills(&mut world, ((0, 0), (512, 384)), size, 7);
    let size = arrow(&mut world, &program, KEY_DOWN, 9);
    fills(&mut world, ((0, 0), (512, 768)), size, 9);
    let size = arrow(&mut world, &program, KEY_DOWN, 10);
    fills(&mut world, ((0, 384), (512, 384)), size, 10);
    // The window is as it was before it was snapped, where it was.
    let size = arrow(&mut world, &program, KEY_DOWN, 11);
    assert_eq!(size, (320, 200));
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left, top), pattern::colour(11, 0, 0));
    assert_eq!(world.colour(100, 600), BACKGROUND);
}

#[test]
fn up_from_the_upper_part_maximizes_and_a_maximized_window_snaps() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 5);
    arrow(&mut world, &program, KEY_LEFT, 6);
    arrow(&mut world, &program, KEY_UP, 7);
    world.key(KEY_LEFTMETA, true);
    world.tap(KEY_UP);
    world.key(KEY_LEFTMETA, false);
    let bar = Theme::basic().bar as u32;
    assert_eq!(world.follow(&program, (320, 200), 8), ((1024, 768 - bar), true));
    world.settle();
    assert_eq!(world.colour(1023, 767), pattern::colour(8, 1023, 767 - bar));
    let size = arrow(&mut world, &program, KEY_RIGHT, 9);
    fills(&mut world, ((512, 0), (512, 768)), size, 9);
    // Maximized and restored from there, it is as it was at first.
    world.key(KEY_LEFTMETA, true);
    world.tap(KEY_UP);
    world.tap(KEY_UP);
    world.key(KEY_LEFTMETA, false);
    world.follow(&program, (320, 200), 10);
    world.follow(&program, (320, 200), 10);
    let size = arrow(&mut world, &program, KEY_DOWN, 11);
    assert_eq!(size, (320, 200));
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left, top), pattern::colour(11, 0, 0));
}

#[test]
fn a_snapped_window_fills_its_zone_of_a_screen_that_changes() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 5);
    let size = arrow(&mut world, &program, KEY_RIGHT, 6);
    fills(&mut world, ((512, 0), (512, 768)), size, 6);
    world.desktop.set(&settings(r#"{"screens": {"virtio0/0": {"scale": 2}}}"#)).unwrap();
    let (size, _) = world.follow(&program, (320, 200), 7);
    world.settle();
    // The right side of 512 by 384 points, each two pixels.
    let (asked, within) = inside((256, 384));
    assert_eq!(size, asked);
    let (left, top) = ((256 + within.0) as u32 * 2, within.1 as u32 * 2);
    assert_eq!(world.colour(left, top), pattern::colour(7, 0, 0));
    assert_eq!(world.colour(left + 1, top + 1), pattern::colour(7, 0, 0));
}

#[test]
fn a_snapped_window_s_line_and_shadow_stay_off_the_screen_beside_it() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let program = world.program();
    world.show(&program, (320, 200), 5);
    // The right side of the first screen: the frame ends at the
    // screen's last column, and the line around it would be on the
    // second screen's first.
    let size = arrow(&mut world, &program, KEY_RIGHT, 6);
    fills(&mut world, ((512, 0), (512, 768)), size, 6);
    for y in [0, 300, 599] {
        assert_eq!(pixel(&mut world, 1, (0, y)), BACKGROUND, "row {y}");
    }
    // Carried to the second screen it fills that screen's right side,
    // and nothing of it is left on the first. Carried on, to the
    // first screen again, it is as it was.
    let carry = |world: &mut World| {
        world.key(KEY_LEFTMETA, true);
        world.key(KEY_LEFTSHIFT, true);
        world.tap(KEY_RIGHT);
        world.key(KEY_LEFTSHIFT, false);
        world.key(KEY_LEFTMETA, false);
    };
    carry(&mut world);
    let (size, _) = world.follow(&program, (320, 200), 7);
    world.settle();
    let (asked, within) = inside((400, 600));
    assert_eq!(size, asked);
    assert_eq!(pixel(&mut world, 1, (400 + within.0, within.1)), pattern::colour(7, 0, 0));
    assert_eq!(pixel(&mut world, 0, (1023, 300)), BACKGROUND);
}

/// The colour a preview's inside shows over the desktop's own.
fn shaded() -> [u8; 3] {
    let chosen = Theme::basic().panel.chosen;
    let over = |colour: u8, under: u8| {
        ((u32::from(colour) * 110 + u32::from(under) * 145 + 127) / 255) as u8
    };
    [
        over(chosen.red, BACKGROUND[0]),
        over(chosen.green, BACKGROUND[1]),
        over(chosen.blue, BACKGROUND[2]),
    ]
}

/// Whether `shows` is `colour`, give or take what a renderer rounds.
fn nearly(shows: [u8; 3], colour: [u8; 3]) -> bool {
    shows.iter().zip(colour).all(|(shows, colour)| shows.abs_diff(colour) <= 2)
}

/// The colour of the line around a preview.
fn line() -> [u8; 3] {
    let line = Theme::basic().panel.chosen_line;
    [line.red, line.green, line.blue]
}

#[test]
fn a_window_dragged_to_an_edge_shows_what_it_fills_there_and_does_when_let_go() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 5);
    let (_, (left, top)) = framed((320, 200));
    world.point(left + 100, top + 15);
    world.button(BTN_LEFT, true);
    // Away from the edges nothing shows but the window.
    world.point(200, 300);
    world.settle();
    assert_eq!(world.colour(700, 100), BACKGROUND);
    assert_eq!(world.colour(9, 9), BACKGROUND);
    // At the left edge: the left side, a line around it and the
    // desktop through it.
    world.point(0, 300);
    world.settle();
    assert_eq!(world.colour(9, 9), line());
    assert_eq!(world.colour(502, 758), line());
    assert!(nearly(world.colour(300, 100), shaded()), "{:?}", world.colour(300, 100));
    assert_eq!(world.colour(4, 4), BACKGROUND);
    assert_eq!(world.colour(700, 100), BACKGROUND);
    // Near the corner: the upper part of that side.
    world.point(0, 10);
    world.settle();
    assert_eq!(world.colour(502, 374), line());
    assert!(nearly(world.colour(300, 300), shaded()));
    assert_eq!(world.colour(300, 600), BACKGROUND);
    // At the top edge: the whole screen.
    world.point(300, 0);
    world.settle();
    assert_eq!(world.colour(1014, 758), line());
    assert!(nearly(world.colour(700, 600), shaded()));
    // Away again, and nothing.
    world.point(300, 300);
    world.settle();
    assert_eq!(world.colour(700, 600), BACKGROUND);
    assert_eq!(world.colour(9, 9), BACKGROUND);
    // Let go at the right edge, the window fills the right side.
    world.point(1023, 300);
    world.button(BTN_LEFT, false);
    let (size, _) = world.follow(&program, (320, 200), 6);
    world.settle();
    fills(&mut world, ((512, 0), (512, 768)), size, 6);
    assert_eq!(world.colour(300, 100), BACKGROUND);
    // Restored by the keys, it is where it was before it was dragged.
    let size = arrow(&mut world, &program, KEY_DOWN, 7);
    fills(&mut world, ((512, 384), (512, 384)), size, 7);
    let size = arrow(&mut world, &program, KEY_DOWN, 8);
    assert_eq!(size, (320, 200));
    let (own_left, own_top) = middle((320, 200));
    assert_eq!(world.colour(own_left, own_top), pattern::colour(8, 0, 0));
    // Let go at the top edge, it is maximized.
    world.point(left + 100, top + 15);
    world.button(BTN_LEFT, true);
    world.point(400, 100);
    world.point(400, 0);
    world.button(BTN_LEFT, false);
    let bar = Theme::basic().bar as u32;
    assert_eq!(world.follow(&program, (320, 200), 9), ((1024, 768 - bar), true));
    world.settle();
    assert_eq!(world.colour(1023, 767), pattern::colour(9, 1023, 767 - bar));
}

#[test]
fn a_snapped_window_dragged_by_its_bar_is_as_it_was_and_snaps_anew_on_the_screen_it_is_let_go_on() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let program = world.program();
    world.show(&program, (320, 200), 5);
    let size = arrow(&mut world, &program, KEY_LEFT, 6);
    fills(&mut world, ((0, 0), (512, 768)), size, 6);
    // Dragged by its bar, it is of the size it had, under the pointer.
    world.point(256, 15);
    world.button(BTN_LEFT, true);
    world.point(300, 300);
    assert_eq!(world.follow(&program, (320, 200), 7), ((320, 200), false));
    // The edge the second screen lies beyond snaps nothing: the pointer
    // goes on to that screen, and to its far edge.
    world.point(1023, 300);
    world.settle();
    assert_eq!(world.colour(700, 100), BACKGROUND);
    for _ in 0..6 {
        let now = world.now();
        world.desktop.moved(now, 400, 0);
        world.settle();
    }
    assert_eq!(pixel(&mut world, 1, (409, 9)), line());
    assert!(nearly(pixel(&mut world, 1, (600, 100)), shaded()));
    assert_eq!(world.colour(700, 100), BACKGROUND);
    world.button(BTN_LEFT, false);
    let (size, _) = world.follow(&program, (320, 200), 8);
    world.settle();
    let (asked, within) = inside((400, 600));
    assert_eq!(size, asked);
    assert_eq!(pixel(&mut world, 1, (400 + within.0, within.1)), pattern::colour(8, 0, 0));
    assert_eq!(pixel(&mut world, 1, (200, 300)), BACKGROUND);
    // Restored, it is where it was before the first snap, on the
    // first screen.
    arrow(&mut world, &program, KEY_DOWN, 9);
    let size = arrow(&mut world, &program, KEY_DOWN, 10);
    assert_eq!(size, (320, 200));
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left, top), pattern::colour(10, 0, 0));
}

/// A box of tiles for `count` windows in the middle of `area`, its
/// corner and its size: where its corner is, and where its tiles lie in
/// it.
pub(super) fn boxed(area: ((i32, i32), (i32, i32)), count: usize) -> ((i32, i32), Grid) {
    let (theme, letters) = (Theme::basic(), Fixed::new());
    let ((left, top), (across, down)) = area;
    let fit = tiles::fit(&theme, &letters, (across, down), count).unwrap();
    let grid = tiles::grid(&theme, &letters, fit, &[]);
    let middle = |room: i32, taken: i32| (room - taken + 1) / 2;
    ((left + middle(across, grid.size.0), top + middle(down, grid.size.1)), grid)
}

/// The middle of the tile `tile` of the box [`boxed`] tells of.
pub(super) fn tile_middle(area: ((i32, i32), (i32, i32)), count: usize, tile: usize) -> (i32, i32) {
    let ((left, top), grid) = boxed(area, count);
    let rect = grid.tiles[tile].rect;
    (left + rect.x + rect.w / 2, top + rect.y + rect.h / 2)
}

/// Where in the place `picture` of a tile the small picture of a window of
/// 320 by 200 lies: whole and in the middle.
fn pictured(picture: Rect) -> Rect {
    let frame = framed((320, 200)).0.frame;
    let (width, height) = (f64::from(frame.w), f64::from(frame.h));
    let by = (f64::from(picture.w) / width).min(f64::from(picture.h) / height).min(1.0);
    let (w, h) = ((width * by).round() as i32, (height * by).round() as i32);
    let (x, y) = (picture.x + (picture.w - w) / 2, picture.y + (picture.h - h) / 2);
    Rect { x, y, w, h }
}

/// Fails unless the first screen shows in `area` the box of the tiles of
/// the windows of `titles`, each of 320 by 200, with the tile `chosen` lit.
/// The windows' pictures are not looked at: the tests of the small pictures
/// do that.
pub(super) fn shows_offer(
    world: &mut World,
    area: ((i32, i32), (i32, i32)),
    titles: &[&str],
    chosen: Option<usize>,
) {
    let face = |title| Face { title, icon: None, elevated: false };
    let faces: Vec<Face<'_>> = titles.iter().copied().map(face).collect();
    shows_tiles(world, area, &faces, chosen);
}

/// As [`shows_offer`], of the tiles `faces`.
pub(super) fn shows_tiles(
    world: &mut World,
    area: ((i32, i32), (i32, i32)),
    faces: &[Face<'_>],
    chosen: Option<usize>,
) {
    let (theme, letters) = (Theme::basic(), Fixed::new());
    let (corner, grid) = boxed(area, faces.len());
    let all = window_frame::panel::bounds(&theme, grid.size);
    let mut drawn = vec![0; Canvas::bytes_of(&all)];
    let canvas = &mut Canvas::over(all, &mut drawn);
    tiles::draw(&theme, &letters, ((0, 0), &grid), faces, chosen, canvas);
    let pictures: Vec<Rect> = grid.tiles.iter().map(|tile| pictured(tile.picture)).collect();
    world.shows_drawn((all, &drawn), corner, &pictures, false);
}

/// The right half and the lower left quarter of a screen of 1024 by 768.
pub(super) const RIGHT_HALF: ((i32, i32), (i32, i32)) = ((512, 0), (512, 768));
pub(super) const LOWER_LEFT: ((i32, i32), (i32, i32)) = ((0, 384), (512, 384));

#[test]
fn after_a_snap_the_other_windows_are_offered_in_each_free_zone_of_the_layout() {
    let mut world = World::one_screen();
    let programs = [world.program(), world.program(), world.program()];
    for (program, (seed, title)) in programs.iter().zip([(7, "One"), (8, "Two"), (9, "Three")]) {
        world.show(program, (320, 200), seed);
        world.ask(program, move |client| client.title(title)).unwrap();
    }
    world.settle();
    // Three fills the left side: the others are offered the right.
    let [one, two, three] = &programs;
    let size = arrow(&mut world, three, KEY_LEFT, 10);
    fills(&mut world, ((0, 0), (512, 768)), size, 10);
    shows_offer(&mut world, RIGHT_HALF, &["Two", "One"], Some(0));
    // A key of the window manager's own does what it does, and the
    // offer is for what is free then: the right side and the part
    // under the window.
    let size = arrow(&mut world, three, KEY_UP, 11);
    fills(&mut world, ((0, 0), (512, 384)), size, 11);
    shows_offer(&mut world, RIGHT_HALF, &["Two", "One"], Some(0));
    shows_offer(&mut world, LOWER_LEFT, &["Two", "One"], None);
    // The keys choose: Two fills the right side, in front and with the
    // keyboard, and One is offered the part that is left.
    world.tap(KEY_TAB);
    world.settle();
    shows_offer(&mut world, RIGHT_HALF, &["Two", "One"], Some(1));
    world.tap(KEY_LEFT);
    world.tap(KEY_ENTER);
    let (size, _) = world.follow(two, (320, 200), 12);
    world.settle();
    fills(&mut world, ((512, 0), (512, 768)), size, 12);
    let heard = world.heard(two, |heard| *heard == Heard::Keyboard(true));
    assert!(heard.contains(&Heard::Active(true)), "{heard:?}");
    shows_offer(&mut world, LOWER_LEFT, &["One"], Some(0));
    // The pointer chooses too.
    let (x, y) = tile_middle(LOWER_LEFT, 1, 0);
    world.click(x, y);
    let (size, _) = world.follow(one, (320, 200), 13);
    world.settle();
    fills(&mut world, ((0, 384), (512, 384)), size, 13);
    // Nothing is left to offer, and the keys are the window's again.
    world.tap(KEY_A);
    let heard = world.heard(one, |heard| matches!(heard, Heard::Key { pressed: false, .. }));
    assert!(heard.contains(&Heard::Key { code: u32::from(KEY_A), pressed: true }), "{heard:?}");
}

#[test]
fn each_offered_tile_has_a_place_for_the_window_s_picture() {
    let mut world = World::one_screen();
    let (first, second) = (world.program(), world.program());
    world.show(&first, (320, 200), 7);
    world.show(&second, (320, 200), 8);
    assert!(world.desktop.picture_places().is_empty());
    arrow(&mut world, &second, KEY_LEFT, 9);
    let places = world.desktop.picture_places();
    let (corner, grid) = boxed(RIGHT_HALF, 1);
    let picture = grid.tiles[0].picture;
    let lies = (corner.0 + picture.x, corner.1 + picture.y);
    assert_eq!(places.len(), 1);
    assert_eq!((places[0].1.loc.x, places[0].1.loc.y), lies);
    assert_eq!((places[0].1.size.w, places[0].1.size.h), (picture.w, picture.h));
}

#[test]
fn an_offer_goes_at_esc_at_any_other_key_and_at_a_press_beside_it() {
    let mut world = World::one_screen();
    let (first, second) = (world.program(), world.program());
    world.show(&first, (320, 200), 7);
    world.show(&second, (320, 200), 8);
    // The tiles are in the middle of the side that is left, over the
    // desktop at these places.
    let (in_right, in_left) = ((768, 384), (256, 384));
    arrow(&mut world, &second, KEY_LEFT, 9);
    assert_ne!(world.colour(in_right.0, in_right.1), BACKGROUND);
    world.tap(KEY_ESC);
    world.settle();
    assert_eq!(world.colour(in_right.0, in_right.1), BACKGROUND);
    // Any other key puts it away too, and is no program's.
    arrow_alone(&mut world, KEY_RIGHT);
    assert_ne!(world.colour(in_left.0, in_left.1), BACKGROUND);
    world.tap(KEY_A);
    world.settle();
    assert_eq!(world.colour(in_left.0, in_left.1), BACKGROUND);
    let told = world.told(&second);
    let of_a =
        |heard: &Heard| matches!(heard, Heard::Key { code, .. } if *code == u32::from(KEY_A));
    assert!(!told.iter().any(of_a), "{told:?}");
    // And a press beside it.
    arrow_alone(&mut world, KEY_LEFT);
    assert_ne!(world.colour(in_right.0, in_right.1), BACKGROUND);
    world.click(900, 100);
    world.settle();
    assert_eq!(world.colour(in_right.0, in_right.1), BACKGROUND);
    // The window that was offered is where it was.
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left + 300, top + 150), pattern::colour(7, 300, 150));
}

/// Has `program` draw its window at each size it is asked for, with
/// the pattern of `seed`, until it is asked for no other. Returns the
/// last, if it was asked for any.
pub(super) fn draws_on(world: &mut World, program: &Program, seed: u32) -> Option<(u32, u32)> {
    let mut last = None;
    loop {
        world.settle();
        let asked = world.told(program).into_iter().rev().find_map(|heard| match heard {
            Heard::Size { width, height, .. } => Some((width as u32, height as u32)),
            _ => None,
        });
        let Some(size) = asked else { return last };
        world.show(program, size, seed);
        last = Some(size);
    }
}

#[test]
fn the_edge_two_snapped_windows_share_resizes_both() {
    let mut world = World::one_screen();
    let (first, second) = (world.program(), world.program());
    world.show(&first, (320, 200), 7);
    world.show(&second, (320, 200), 8);
    // The second on the left and, from the offer, the first on the
    // right.
    arrow(&mut world, &second, KEY_LEFT, 9);
    world.tap(KEY_ENTER);
    let (size, _) = world.follow(&first, (320, 200), 10);
    world.settle();
    fills(&mut world, ((512, 0), (512, 768)), size, 10);
    // The right edge of the left one, dragged a hundred to the right:
    // each program is asked for one size at a time, and has the last.
    world.point(510, 400);
    world.button(BTN_LEFT, true);
    world.point(560, 400);
    world.point(610, 400);
    let left = draws_on(&mut world, &second, 11).unwrap();
    let right = draws_on(&mut world, &first, 12).unwrap();
    world.button(BTN_LEFT, false);
    assert_eq!(draws_on(&mut world, &second, 11), None);
    assert_eq!(draws_on(&mut world, &first, 12), None);
    fills(&mut world, ((0, 0), (612, 768)), left, 11);
    fills(&mut world, ((612, 0), (412, 768)), right, 12);
    // The sides meet there for a window that is snapped after.
    let size = arrow(&mut world, &first, KEY_UP, 13);
    fills(&mut world, ((612, 0), (412, 384)), size, 13);
    // The lower edge of a part moves where that side's parts meet.
    world.point(612 + 200, 382);
    world.button(BTN_LEFT, true);
    world.point(612 + 200, 482);
    world.button(BTN_LEFT, false);
    let size = draws_on(&mut world, &first, 14).unwrap();
    fills(&mut world, ((612, 0), (412, 484)), size, 14);
    let size = arrow(&mut world, &first, KEY_DOWN, 15);
    fills(&mut world, ((612, 0), (412, 768)), size, 15);
    let size = arrow(&mut world, &first, KEY_DOWN, 16);
    fills(&mut world, ((612, 484), (412, 284)), size, 16);
    // An edge that lies along the screen's own resizes that window
    // alone, which is snapped no more: the sides meet where they did.
    world.point(1022, 600);
    world.button(BTN_LEFT, true);
    world.point(922, 600);
    world.button(BTN_LEFT, false);
    let size = draws_on(&mut world, &first, 17).unwrap();
    fills(&mut world, ((612, 484), (312, 284)), size, 17);
    assert_eq!(draws_on(&mut world, &second, 11), None);
}

#[test]
fn a_window_on_the_right_whose_program_lags_a_split_stays_against_the_screen_s_edge() {
    let mut world = World::one_screen();
    let (first, second) = (world.program(), world.program());
    world.show(&first, (320, 200), 7);
    world.show(&second, (320, 200), 8);
    arrow(&mut world, &second, KEY_LEFT, 9);
    world.tap(KEY_ENTER);
    world.follow(&first, (320, 200), 10);
    world.settle();
    // The split goes fifty to the right and, before the right window's
    // program has drawn for that, fifty further.
    world.point(510, 400);
    world.button(BTN_LEFT, true);
    world.point(560, 400);
    world.point(610, 400);
    let (size, _) = world.follow(&first, (320, 200), 12);
    world.settle();
    // What it drew is fifty wider than its zone is now, and lies
    // against the right edge: the lag shows at the split.
    fills(&mut world, ((562, 0), (462, 768)), size, 12);
    world.button(BTN_LEFT, false);
}

#[test]
fn a_window_along_a_split_that_was_dragged_is_as_it_was_when_dragged_by_its_bar() {
    let mut world = World::one_screen();
    let (first, second) = (world.program(), world.program());
    world.show(&first, (320, 200), 7);
    world.show(&second, (280, 180), 8);
    // The second on the left and, from the offer, the first on the
    // right. The edge they share is dragged a hundred to the right,
    // and both have drawn the last size when it is let go.
    arrow(&mut world, &second, KEY_LEFT, 9);
    world.tap(KEY_ENTER);
    world.follow(&first, (320, 200), 10);
    world.settle();
    world.point(510, 400);
    world.button(BTN_LEFT, true);
    world.point(610, 400);
    draws_on(&mut world, &second, 11).unwrap();
    draws_on(&mut world, &first, 12).unwrap();
    world.button(BTN_LEFT, false);
    world.settle();
    // Dragged by its bar the left one is asked for the size it had
    // before it was snapped, and for nothing after it has drawn that.
    world.point(300, 15);
    world.button(BTN_LEFT, true);
    world.point(420, 330);
    assert_eq!(world.follow(&second, (320, 200), 13), ((280, 180), false));
    assert_eq!(draws_on(&mut world, &second, 13), None);
    assert_eq!(world.colour(20, 700), BACKGROUND);
    world.button(BTN_LEFT, false);
}

/// Has the pointer rest where it is for longer than the picker of
/// layouts, or a button's name, waits.
pub(super) fn rest(world: &mut World) {
    for _ in 0..270 {
        world.turn();
    }
    world.settle();
}

/// The middle of the maximize button of a window whose frame's box is
/// `frame` wide and high with its corner at `corner`, and where the
/// corner of the picker is under it: in the middle of the button's
/// width, or as near to that as leaves it whole on a screen 1024 wide.
pub(super) fn picker_under(corner: (i32, i32), frame: (i32, i32)) -> ((i32, i32), (i32, i32)) {
    let ((width, height), _) = inside(frame);
    let layout =
        Layout::of(&Theme::basic(), (width as i32, height as i32), Shape::Normal, Bar::Full, None);
    let button = layout.button(Button::Maximize);
    let (left, top) = (corner.0 + button.x, corner.1 + button.y);
    let (across, _) = picker_placed().size;
    let under = (left + (button.w - across) / 2).min(1024 - across);
    ((left + button.w / 2, top + button.h / 2), (under, top + button.h))
}

/// The parts of the layouts a screen of `width` by `height` offers.
pub(super) fn parts(width: i32, height: i32) -> Vec<Vec<Part>> {
    let offered = windows::layouts::Layout::offered((width, height).into());
    offered.into_iter().map(windows::layouts::Layout::parts).collect()
}

/// Where the targets of the picker lie on a screen of 1024 by 768.
pub(super) fn picker_placed() -> Placed {
    let layouts = parts(1024, 768);
    let menu = Menu { layouts: &layouts, columns: 3, name: Some(LAYOUTS) };
    picker::place(&Theme::basic(), &Fixed::new(), &menu)
}

/// Fails unless the first screen shows the picker with its corner at
/// `corner`, the target `hot` lit and the digits `numbers`.
pub(super) fn shows_picker(
    world: &mut World,
    corner: (i32, i32),
    hot: Option<usize>,
    numbers: Numbers,
) {
    let (theme, letters) = (Theme::basic(), Fixed::new());
    let layouts = parts(1024, 768);
    // The pointer is told what a click on its button does.
    let name = if numbers == Numbers::None { "Maximize" } else { LAYOUTS };
    let menu = Menu { layouts: &layouts, columns: 3, name: Some(name) };
    let (width, height) = picker_placed().size;
    let all = Rect::new(0, 0, width, height);
    let mut drawn = vec![0; Canvas::bytes_of(&all)];
    let canvas = &mut Canvas::over(all, &mut drawn);
    picker::draw(&theme, &letters, &menu, hot, numbers, canvas);
    world.shows_drawn((all, &drawn), corner, &[], false);
}

#[test]
fn the_pointer_resting_on_the_maximize_button_is_shown_the_layouts_to_pick_from() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 5);
    let (layout, at) = framed((320, 200));
    let (on, corner) = picker_under(at, (layout.frame.w, layout.frame.h));
    let targets = picker_placed().targets;
    // A point of the first picture's plate, between its two targets.
    let plate = Theme::basic().panel.zone.plate;
    let plate = [plate.red, plate.green, plate.blue];
    let between = targets[0].rect;
    let between = (between.right(), between.y + 4);
    let in_first =
        |corner: (i32, i32)| ((corner.0 + between.0) as u32, (corner.1 + between.1) as u32);
    let shows_first = |world: &mut World, corner| {
        let (x, y) = in_first(corner);
        world.colour(x, y) == plate
    };
    // The pointer comes to the button: nothing shows until it has been
    // there half a second.
    world.point(on.0, on.1);
    world.settle();
    assert!(!shows_first(&mut world, corner));
    rest(&mut world);
    assert!(shows_first(&mut world, corner));
    shows_picker(&mut world, corner, None, Numbers::None);
    // The target under the pointer is lit, and a click on it snaps the
    // window to what it stands for: the lower part of the right side
    // of one large and two stacked.
    let lower = targets[10].rect;
    world.point(corner.0 + lower.x + 10, corner.1 + lower.y + 10);
    world.settle();
    shows_picker(&mut world, corner, Some(10), Numbers::None);
    world.button(BTN_LEFT, true);
    world.button(BTN_LEFT, false);
    let (size, _) = world.follow(&program, (320, 200), 6);
    world.settle();
    fills(&mut world, ((512, 384), (512, 384)), size, 6);
    assert!(!shows_first(&mut world, corner));
    // It shows again for the button where it is now, and goes when the
    // pointer leaves it and the button.
    let (on, corner) = picker_under((512, 384), (512, 384));
    world.point(on.0, on.1);
    rest(&mut world);
    shows_picker(&mut world, corner, None, Numbers::None);
    world.point(on.0, corner.1 + picker_placed().size.1 - 3);
    world.settle();
    shows_picker(&mut world, corner, None, Numbers::None);
    world.point(600, 500);
    world.settle();
    assert!(!shows_first(&mut world, corner));
    // A click on the button does what it does, with the picker or not.
    world.point(on.0, on.1);
    rest(&mut world);
    shows_picker(&mut world, corner, None, Numbers::None);
    world.button(BTN_LEFT, true);
    world.button(BTN_LEFT, false);
    let bar = Theme::basic().bar as u32;
    assert_eq!(world.follow(&program, (320, 200), 7), ((1024, 768 - bar), true));
    world.settle();
    assert_eq!(world.colour(1023, 767), pattern::colour(7, 1023, 767 - bar));
}

#[test]
fn the_window_menu_restores_a_snapped_window_and_maximizes_it() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 5);
    let size = arrow(&mut world, &program, KEY_LEFT, 6);
    fills(&mut world, ((0, 0), (512, 768)), size, 6);
    // The menu of a snapped window: it is restored to be moved or
    // resized, and can be maximized as it is.
    let menu = menu_of(&["Move", "Size"], &[], false);
    let bar = Theme::basic().bar;
    world.chord(KEY_LEFTALT, KEY_SPACE);
    world.settle();
    world.shows_menu(&menu, None, (0, bar));
    world.tap(KEY_DOWN);
    world.tap(KEY_ENTER);
    assert_eq!(world.follow(&program, (320, 200), 7), ((320, 200), false));
    world.settle();
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left, top), pattern::colour(7, 0, 0));
    assert_eq!(world.colour(100, 600), BACKGROUND);
}
