// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What windowd draws itself on a screen that shows a point as more
//! than a pixel (ADR 0878): a frame, the window menu, a tip and a
//! notice are drawn for that screen's pixels, from the theme as it is
//! in them, and are not a smaller drawing made larger.

use input::abi::{
    KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT,
    KEY_RIGHT, KEY_SPACE, KEY_UP,
};
use window_frame::banner::{self, Run};
use window_frame::letters::Fixed;
use window_frame::{Bar, Button, Canvas, Layout, Rect, Shape, Theme, Zoom, tip};
use window_protocols::client::SceneTarget;
use window_protocols::shell::{SceneKind, WHOLE};

use super::desktopd::Desktopd;
use super::managed::{menu, on};
use super::moving::{Shot, frames, is_at_rest};
use super::notices::{banner_of, notice, notify};
use super::screens::{pixel, placed, point_in, set, to_second};
use super::seeing::point_to;
use super::snap::rest;
use super::{Program, World, look, wide};
use crate::screens::BACKGROUND;

/// The size of the windows of these tests, in points, and the shade
/// they are all over.
pub(super) const SIZE: (u32, u32) = (160, 100);
pub(super) const SHADE: u8 = 200;

pub(super) fn zoom(number: f64) -> Zoom {
    Zoom::of(number).expect("a zoom")
}

/// The pixel of a screen at `zoom` that the point (`x`, `y`) of its
/// area is at.
pub(super) fn pixels(zoom: Zoom, (x, y): (i32, i32)) -> (i32, i32) {
    let pixel = |points: i32| (f64::from(points) * zoom.number()).round() as i32;
    (pixel(x), pixel(y))
}

/// The theme in the pixels of a screen at `zoom`, and the frame of a
/// window of [`SIZE`] points laid out in them.
fn frame(zoom: Zoom) -> (Theme, Layout) {
    let theme = Theme::basic().zoomed(zoom);
    let surface = zoom.size((SIZE.0 as i32, SIZE.1 as i32));
    let layout = Layout::of(&theme, surface, Shape::Normal, Bar::Full, None);
    (theme, layout)
}

/// Fails unless the screen at place `screen` shows the frame of a
/// window of [`SIZE`] points as it is drawn for a screen at `zoom`,
/// the corner of its box at the screen's pixel `corner`, and the
/// window's own shade in every pixel the frame leaves it. Where the
/// window's pixels are not the screen's one for one, the last of them
/// at each edge fade into the line around them, by half at the most.
pub(super) fn shows_frame(world: &mut World, screen: usize, zoom: Zoom, corner: (i32, i32)) {
    let (theme, layout) = frame(zoom);
    let bounds = layout.bounds();
    let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
    let canvas = &mut Canvas::over(bounds, &mut drawn);
    window_frame::draw::frame(&theme, &Fixed::new(), &layout, &look(true), canvas);
    world.shows_drawn_on(screen, (bounds, &drawn), corner, &[layout.content], true);
    let (width, shows) = world.shows(screen);
    let (across, down) = (width as i32, (shows.len() / 4) as i32 / width as i32);
    let own = layout.content;
    for (x, y) in (own.y..own.bottom()).flat_map(|y| (own.x..own.right()).map(move |x| (x, y))) {
        let (column, row) = (corner.0 + x, corner.1 + y);
        if (0..across).contains(&column) && (0..down).contains(&row) {
            let at = ((row * across + column) * 4) as usize;
            let edge = x == own.x || y == own.y || x == own.right() - 1 || y == own.bottom() - 1;
            if edge && !zoom.is_whole() {
                let faded = SHADE / 2 - 4..=SHADE;
                assert!(shows[at..at + 3].iter().all(|part| faded.contains(part)), "({x}, {y})");
            } else {
                assert_eq!(shows[at..at + 3], [SHADE; 3], "({x}, {y})");
            }
        }
    }
}

/// Holds Super and Shift and taps `arrow`: the window goes to the next
/// screen that way.
fn carry(world: &mut World, arrow: u16) {
    world.key(KEY_LEFTMETA, true);
    world.key(KEY_LEFTSHIFT, true);
    world.tap(arrow);
    world.key(KEY_LEFTSHIFT, false);
    world.key(KEY_LEFTMETA, false);
    world.settle();
}

/// Moves the window with the keys: the window menu's Move, `taps` of
/// `arrow`, each sixteen points, and Enter.
pub(super) fn step(world: &mut World, arrow: u16, taps: usize) {
    world.chord(KEY_LEFTALT, KEY_SPACE);
    world.tap(KEY_DOWN);
    world.tap(KEY_ENTER);
    for _ in 0..taps {
        world.tap(arrow);
    }
    world.tap(KEY_ENTER);
    world.settle();
}

#[test]
fn a_frame_is_drawn_in_the_pixels_of_its_screen_at_any_zoom() {
    // A screen of 1024 by 768 pixels is so many points at each zoom.
    let screens =
        [("1.25", (820, 615)), ("1.5", (683, 512)), ("2", (512, 384)), ("2.5", (410, 308))];
    for (scale, area) in screens {
        let mut world = World::one_screen();
        set(&mut world, &format!(r#"{{"screens": {{"virtio0/0": {{"scale": {scale}}}}}}}"#));
        let program = world.program();
        world.ask(&program, |client| client.show_plain(SIZE, SHADE).unwrap());
        world.settle();
        let zoom = zoom(scale.parse().unwrap());
        let (corner, _) = placed(area, SIZE);
        shows_frame(&mut world, 0, zoom, pixels(zoom, corner));
    }
}

#[test]
fn a_frame_keeps_whole_lines_wherever_its_window_is_dragged() {
    let mut world = World::one_screen();
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 1.25}}}"#);
    let program = world.program();
    world.ask(&program, |client| client.show_plain(SIZE, SHADE).unwrap());
    world.settle();
    let quarter_more = zoom(1.25);
    let (corner, _) = placed((820, 615), SIZE);
    // A point at a time, the frame's corner falls on every part of a
    // pixel there is: the frame is the same pixels from the nearest.
    for _ in 0..4 {
        step(&mut world, KEY_RIGHT, 1);
    }
    world.chord(KEY_LEFTALT, KEY_SPACE);
    world.tap(KEY_DOWN);
    world.tap(KEY_ENTER);
    for by in 1..=5 {
        world.key(KEY_LEFTCTRL, true);
        world.tap(KEY_RIGHT);
        world.tap(KEY_DOWN);
        world.key(KEY_LEFTCTRL, false);
        world.settle();
        let at = (corner.0 + 64 + by, corner.1 + by);
        shows_frame(&mut world, 0, quarter_more, pixels(quarter_more, at));
    }
    world.tap(KEY_ENTER);
}

#[test]
fn a_window_carried_to_a_screen_of_another_zoom_has_its_frame_drawn_anew_for_it() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    set(&mut world, r#"{"screens": {"virtio0/1": {"scale": 2}}}"#);
    let program = world.program();
    world.ask(&program, |client| client.show_plain(SIZE, SHADE).unwrap());
    world.settle();
    let (corner, _) = placed((1024, 768), SIZE);
    shows_frame(&mut world, 0, Zoom::ONE, corner);
    // The second screen's 800 by 600 pixels are 400 by 300 points: a
    // place is carried to the whole point at or before it.
    carry(&mut world, KEY_RIGHT);
    let twice = zoom(2.0);
    let carried = (corner.0 * 400 / 1024, corner.1 * 300 / 768);
    shows_frame(&mut world, 1, twice, pixels(twice, carried));
    // Carried back, it is where it was, to the point.
    carry(&mut world, KEY_LEFT);
    shows_frame(&mut world, 0, Zoom::ONE, corner);
}

#[test]
fn a_window_over_two_screens_is_drawn_for_the_one_most_of_it_is_on() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    set(&mut world, r#"{"screens": {"virtio0/1": {"scale": 2}}}"#);
    let program = world.program();
    world.ask(&program, |client| client.show_plain(SIZE, SHADE).unwrap());
    world.settle();
    let (corner, within) = placed((1024, 768), SIZE);
    let (_, plain) = frame(Zoom::ONE);
    // Up beside the second screen, which is 300 points high, and right
    // until some forty points of the frame's width are over it.
    step(&mut world, KEY_UP, 10);
    let top = corner.1 - 160;
    let taps = ((1024 + 40 - plain.frame.w - corner.0 + 15) / 16) as usize;
    step(&mut world, KEY_RIGHT, taps);
    let left = corner.0 + 16 * taps as i32;
    let over = left + plain.frame.w - 1024;
    assert!((40..56).contains(&over), "{over}");
    // Most of it is on the first screen, which shows its frame as
    // drawn for a pixel a point.
    shows_frame(&mut world, 0, Zoom::ONE, (left, top));
    // The second shows the rest of the same picture, each pixel four:
    // none of the desktop shows inside the frame, and its line ends
    // where the frame does.
    let row = (top + within.1 + 50) * 2;
    for x in 0..over * 2 - 2 {
        assert_ne!(pixel(&mut world, 1, (x, row)), BACKGROUND, "column {x}");
    }
    assert_eq!(pixel(&mut world, 1, (0, row)), [SHADE; 3]);
    assert_eq!(pixel(&mut world, 1, (over * 2 + 2, row)), BACKGROUND);
    // Further right, most of it is on the second: the frame is drawn
    // anew for that screen's pixels, and the first shows it smaller.
    step(&mut world, KEY_RIGHT, 4);
    let twice = zoom(2.0);
    shows_frame(&mut world, 1, twice, pixels(twice, (left + 64 - 1024, top)));
    let row = top + within.1 + 50;
    for x in left + 64 + 2..1024 {
        assert_ne!(pixel(&mut world, 0, (x, row)), BACKGROUND, "column {x}");
    }
    assert_eq!(pixel(&mut world, 0, (left + 64 - 3, row)), BACKGROUND);
}

#[test]
fn the_window_menu_and_a_tip_are_drawn_in_the_pixels_of_their_screen() {
    let mut world = World::one_screen();
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 1.5}}}"#);
    let program = world.program();
    world.ask(&program, |client| client.show_plain(SIZE, SHADE).unwrap());
    world.settle();
    let half_more = zoom(1.5);
    let (corner, _) = placed((683, 512), SIZE);
    let (basic, letters) = (Theme::basic(), Fixed::new());
    let theme = basic.zoomed(half_more);
    let plain = Layout::of(&basic, (SIZE.0 as i32, SIZE.1 as i32), Shape::Normal, Bar::Full, None);

    // The menu's corner is the pixel nearest its place under the title
    // bar, and it is as many pixels wide as its width in points makes.
    world.chord(KEY_LEFTALT, KEY_SPACE);
    world.settle();
    let entries = menu(false);
    let width = half_more.pixels(wide(&entries));
    let (width, height) = window_frame::panel::place(&theme, width, &entries).size;
    let all = Rect::new(0, 0, width, height);
    let mut drawn = vec![0; Canvas::bytes_of(&all)];
    let canvas = &mut Canvas::over(all, &mut drawn);
    window_frame::panel::draw(&theme, &letters, width, &entries, None, canvas);
    // The screen has no room for all of it under the title bar.
    let rows = window_frame::panel::place(&basic, wide(&entries), &entries).size.1;
    let under_bar = pixels(half_more, (corner.0, (corner.1 + plain.bar_rows()).min(512 - rows)));
    world.shows_drawn((all, &drawn), under_bar, &[], false);
    world.tap(KEY_ESC);
    world.settle();

    // The tip of Close: where the theme in points puts it, drawn from
    // the theme in pixels.
    let close = on(&plain, Button::Close);
    point_in(&mut world, (683, 512), (corner.0 + close.0, corner.1 + close.1));
    rest(&mut world);
    let button = plain.button(Button::Close);
    let (across, _) = tip::size(&basic, &letters, "Close");
    let below = corner.1 + button.y + button.h + basic.tip.below;
    let at = pixels(half_more, (corner.0 + button.x + (button.w - across) / 2, below));
    let (width, height) = tip::size(&theme, &letters, "Close");
    let all = Rect::new(0, 0, width, height);
    let mut drawn = vec![0; Canvas::bytes_of(&all)];
    tip::draw(&theme, &letters, "Close", &mut Canvas::over(all, &mut drawn));
    world.shows_drawn((all, &drawn), at, &[], false);
}

#[test]
fn a_notice_is_drawn_anew_when_its_screen_s_zoom_changes() {
    let mut world = World::one_screen();
    notify(&mut world, notice("Backup finished"));
    let notice = notice("Backup finished");
    let body = [Run::Words(notice.body.as_str())];
    let banner = banner_of(&notice, &body);
    let (basic, letters) = (Theme::basic(), Fixed::new());
    let shows = |world: &mut World, zoom: Zoom, across: i32| {
        let theme = basic.zoomed(zoom);
        let bounds = banner::place(&theme, &letters, &banner).bounds;
        let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
        banner::draw(&theme, &letters, &banner, &mut Canvas::over(bounds, &mut drawn));
        // Its box is a margin from the top and from the right of the
        // screen's points.
        let sizes = &basic.banner;
        let corner = (across - sizes.margin - sizes.width, sizes.margin);
        world.shows_drawn((bounds, &drawn), pixels(zoom, corner), &[], true);
    };
    shows(&mut world, Zoom::ONE, 1024);
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 2}}}"#);
    shows(&mut world, zoom(2.0), 512);
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 1.25}}}"#);
    shows(&mut world, zoom(1.25), 820);
}

#[test]
fn a_view_of_one_screen_has_nothing_drawn_again_on_another() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    set(&mut world, r#"{"screens": {"virtio0/1": {"scale": 2}}}"#);
    to_second(&mut world);
    // Its pixels are four of the screen's each, with hard edges.
    let program = world.program();
    world.show(&program, SIZE, 5);
    let desktopd = Desktopd::on(&mut world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    let scene = desktopd.shell.scene(&output, SceneKind::Spread).unwrap();
    is_at_rest(&mut world);
    let (before, from) = (Shot::of(&mut world, 1), world.showed());
    scene.set_ground(WHOLE / 2).unwrap();
    for leaves in [false, true] {
        if leaves { scene.leave(100) } else { scene.commit(100) }.unwrap();
        desktopd.catches_up(&mut world);
        is_at_rest(&mut world);
        let showed = world.showed_since(from);
        assert!(showed.iter().all(|showed| showed.pipe == 0) && !showed.is_empty());
        assert_eq!(before, Shot::of(&mut world, 1));
    }
}

#[test]
fn a_view_that_fades_away_has_its_windows_as_smooth_as_they_were_until_it_is_over() {
    let mut world = World::one_screen();
    let text = r#"{"look": {"motion": "reduced"}, "screens": {"virtio0/0": {"scale": 2}}}"#;
    set(&mut world, text);
    let program = world.program();
    world.show(&program, SIZE, 5);
    let desktopd = Desktopd::on(&mut world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    let scene = desktopd.shell.scene(&output, SceneKind::Spread).unwrap();
    is_at_rest(&mut world);
    let own = Shot::of(&mut world, 0);
    // The view has the window in its own place: nothing but its pixels'
    // edges is another there.
    let window = desktopd.window(&mut world, 0).id;
    let frame = world.desktop.shell().windows.opened()[0].frame();
    let place = (frame.loc.x, frame.loc.y, frame.size.w as u32, frame.size.h as u32);
    scene.set_target(SceneTarget { window, place, strength: WHOLE }, &desktopd.windows).unwrap();
    scene.commit(0).unwrap();
    desktopd.catches_up(&mut world);
    is_at_rest(&mut world);
    let smooth = Shot::of(&mut world, 0);
    assert_ne!(own, smooth);
    scene.leave(100).unwrap();
    world.ask(&desktopd.program, |client| client.caught_up().unwrap());
    let (shots, _) = frames(&mut world);
    let [fades @ .., last] = &shots[..] else { panic!("no frames") };
    assert!(fades.len() > 2 && *last == own, "{} frames", fades.len());
    for (at, shot) in fades.iter().enumerate() {
        // Within the window: at its edges its pixels fade into the frame.
        for (x, y) in (320..500).flat_map(|y| (360..660).map(move |x| (x, y))) {
            let (shows, was) = (shot.at(x, y), smooth.at(x, y));
            let near = shows.iter().zip(was).all(|(shows, was)| shows.abs_diff(was) <= 3);
            assert!(near, "frame {at} at ({x}, {y}): {shows:?}, which was {was:?}");
        }
    }
}

/// A window of [`SIZE`] all of one shade, whose program says with
/// `covers` that it hides what is under it. Its pixels say how much each
/// covers, which is all.
fn shaded(world: &mut World, shade: u8, covers: bool) -> Program {
    let program = world.program();
    world.ask(&program, move |client| {
        client.cover(covers);
        let pixels = [shade, shade, shade, 255].repeat((SIZE.0 * SIZE.1) as usize);
        client.show_pixels(SIZE, &pixels).unwrap();
    });
    world.settle();
    program
}

#[test]
fn what_lies_under_a_window_does_not_show_at_the_edges_of_its_content() {
    for covers in [false, true] {
        let mut world = World::one_screen();
        set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 1.25}}}"#);
        // The dark one is a step down and right: its corner is over the
        // white one's content.
        let _white = shaded(&mut world, 255, false);
        let _dark = shaded(&mut world, 40, covers);
        let quarter_more = zoom(1.25);
        let (corner, _) = placed((820, 615), SIZE);
        let (left, top) = pixels(quarter_more, (corner.0 + 32, corner.1 + 32));
        let (_, layout) = frame(quarter_more);
        // The dark window's pixels are a point each, shown a pixel and a
        // quarter: the last at each edge fade, into the line around the
        // content and not into the white under it.
        let own = layout.content;
        for (x, y) in [(own.x, own.y), (own.x + 40, own.y), (own.x, own.y + 40)] {
            let shows = pixel(&mut world, 0, (left + x, top + y));
            assert!(shows.iter().all(|part| *part <= 40), "({x}, {y}): {shows:?}, {covers}");
        }
        assert_eq!(pixel(&mut world, 0, (left + own.x + 40, top + own.y + 40)), [40; 3]);
    }
}

#[test]
fn what_lies_under_a_window_does_not_show_at_its_edges_under_a_smooth_magnifier() {
    for covers in [false, true] {
        let mut world = World::one_screen();
        let _white = shaded(&mut world, 255, false);
        let (corner, within) = placed((1024, 768), SIZE);
        let (left, top) = (corner.0 + 32 + within.0, corner.1 + 32 + within.1);
        point_to(&mut world, f64::from(left), f64::from(top));
        set(&mut world, r#"{"magnifier": {"on": true, "percent": 800, "smooth": true}}"#);
        // Where the dark one comes, the screen was white.
        let _dark = shaded(&mut world, 40, covers);
        // The pointer stays where it is, and the window's first point is
        // eight pixels from there, the first four of which fade.
        let shows = |world: &mut World, right, down| pixel(world, 0, (left + right, top + down));
        for (right, down) in [(0, 0), (1, 1), (200, 0), (0, 200)] {
            let shown = shows(&mut world, right, down);
            assert!(shown.iter().all(|part| *part <= 40), "({right}, {down}): {shown:?}, {covers}");
        }
        assert_eq!(shows(&mut world, 200, 200), [40; 3]);
    }
}
