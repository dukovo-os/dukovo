// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's aids for seeing: a color filter over everything the
//! screens show (ADR 0887), and the magnifier, as the whole screen
//! (ADR 0886) or as a lens around the pointer (ADR 0894).

use display_pattern::pattern;
use input::abi::{
    KEY_C, KEY_EQUAL, KEY_ESC, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_M, KEY_MINUS, KEY_SPACE,
};
use screen_colors::filter::{Filter, Kind};
use serde_json::Value;
use settings_file::desktop::Whose;
use smithay::backend::input::AxisSource;
use window_frame::banner::{self, Run};
use window_frame::letters::Fixed;
use window_frame::{Bar, Canvas, Layout, Shape, Theme, Zoom, theme};
use window_test::{Heard, Spot};

use super::direct::fills;
use super::full::asks;
use super::glass::dress;
use super::notices::{banner_of, notice, notify};
use super::screens::placed;
use super::zoomed::{SHADE, SIZE, pixels, shows_frame, zoom};
use super::{Program, World, look, middle};
use crate::settings::{Choice, Looks, Settings, Tint};

/// Has the desktop be as the settings file of `text` says, with
/// nothing fading as on every desktop of the tests.
pub(super) fn set(world: &mut World, text: &str) {
    let look = Looks { still: true, ..Looks::default() };
    let mut settings = Settings { look, ..Settings::default() };
    let wrong = settings.lay("windowd.json", text, Whose::Person);
    assert!(wrong.is_empty(), "{wrong:?}");
    world.desktop.set(&settings).unwrap();
    world.settle();
}

/// What the first screen shows, each pixel through `filter`.
fn through(world: &mut World, filter: &Filter) -> Vec<u8> {
    let (_, mut pixels) = world.shows(0);
    filter.row(&mut pixels);
    pixels
}

/// Presses Super+Ctrl+C.
fn turn_colors(world: &mut World) {
    world.key(KEY_LEFTMETA, true);
    world.chord(KEY_LEFTCTRL, KEY_C);
    world.key(KEY_LEFTMETA, false);
    world.settle();
}

/// Has `program` draw its window anew in one `shade` of gray.
fn repaints(world: &mut World, program: &Program, shade: u8) {
    world.ask(program, move |client| client.repaint(shade)).unwrap();
    world.settle();
}

#[test]
fn a_filter_changes_every_pixel_a_screen_shows_and_none_twice() {
    for shared in [false, true] {
        let mut world = World::new(&[Some((1024, 768))], shared);
        let program = world.program();
        world.show(&program, (320, 200), 7);
        world.settle();
        for kind in [Kind::Inverted, Kind::Grayscale, Kind::RedGreen, Kind::BlueYellow] {
            set(&mut world, "{}");
            let filter = Filter::of(kind, 100).unwrap();
            let filtered = through(&mut world, &filter);
            set(&mut world, &format!(r#"{{"colors": {{"filter": "{}"}}}}"#, kind.word()));
            assert!(world.shows(0).1 == filtered, "{kind:?}, shared: {shared}");
        }
        // A part of the screen that is drawn anew is filtered, and the
        // rest stays as it was filtered before: in each of the pictures
        // the frames are drawn in by turns.
        let filter = Filter::of(Kind::BlueYellow, 100).unwrap();
        for shade in [0x30, 0x60, 0x90, 0xc0] {
            let before = world.showed();
            repaints(&mut world, &program, shade);
            let showed = world.showed_since(before);
            let partial = |damage: &Vec<_>| !damage.is_empty() && damage.len() < 8;
            assert!(showed.iter().all(|showed| partial(&showed.damage)), "{showed:?}");
            let shown = world.shows(0).1;
            set(&mut world, r#"{"colors": {"filter": "blue-yellow", "on": false}}"#);
            assert!(shown == through(&mut world, &filter), "{shade:#x}, shared: {shared}");
            set(&mut world, r#"{"colors": {"filter": "blue-yellow"}}"#);
        }
    }
}

#[test]
fn a_filter_s_strength_is_how_much_of_it_shows() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.settle();
    let half = Filter::of(Kind::Grayscale, 50).unwrap();
    let filtered = through(&mut world, &half);
    set(&mut world, r#"{"colors": {"filter": "grayscale", "strength": 50}}"#);
    assert!(world.shows(0).1 == filtered);
    // At no strength nothing is filtered, and nothing is drawn for it.
    let plain = Filter::of(Kind::Inverted, 100).unwrap();
    set(&mut world, "{}");
    let shown = world.shows(0).1;
    set(&mut world, r#"{"colors": {"filter": "grayscale", "strength": 0}}"#);
    assert!(world.shows(0).1 == shown);
    assert!(through(&mut world, &plain) != shown);
}

#[test]
fn a_tint_shows_alone_and_after_a_filter_and_not_in_hours_that_are_never() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.settle();
    let plain = world.shows(0).1;
    let tint = screen_colors::tint::tint(60).unwrap();
    let mut warm = plain.clone();
    tint.filter().row(&mut warm);
    assert!(warm != plain);
    set(&mut world, r#"{"tint": {"on": true, "warmth": 60}}"#);
    assert!(world.shows(0).1 == warm);
    // The filter is applied first and the tint over what it made.
    let gray = Filter::of(Kind::Grayscale, 100).unwrap();
    let mut both = plain.clone();
    gray.tinted(tint).row(&mut both);
    set(&mut world, r#"{"colors": {"filter": "grayscale"}, "tint": {"on": true, "warmth": 60}}"#);
    assert!(world.shows(0).1 == both);
    // A correction carries some colors beyond what a channel holds, and
    // the tint makes those what it makes of all of the channel.
    let red_green = Filter::of(Kind::RedGreen, 100).unwrap();
    let mut both = plain.clone();
    red_green.row(&mut both);
    tint.filter().row(&mut both);
    set(&mut world, r#"{"colors": {"filter": "red-green"}, "tint": {"on": true, "warmth": 60}}"#);
    let near = world.shows(0).1.iter().zip(&both).all(|(one, two)| one.abs_diff(*two) <= 1);
    assert!(near, "one pass is not within one of two");
    // Hours that begin when they end are never, and warmth 0 is no tint.
    let never = Tint { on: true, warmth: 60, from: Some(420), to: Some(420) };
    world.desktop.set(&Settings { tint: never, ..Settings::default() }).unwrap();
    world.settle();
    assert!(world.shows(0).1 == plain);
    set(&mut world, r#"{"tint": {"on": true, "warmth": 0}}"#);
    assert!(world.shows(0).1 == plain);
    set(&mut world, r#"{"tint": {"on": false, "warmth": 60}}"#);
    assert!(world.shows(0).1 == plain);
}

#[test]
fn a_filtered_screen_shows_no_program_s_buffer_from_where_it_is() {
    let mut world = World::one_screen();
    let program = world.program();
    fills(&mut world, &program, 6);
    assert!(world.desktop.straight(0).0.is_some());
    set(&mut world, r#"{"colors": {"filter": "inverted"}}"#);
    // The program's pixels are its own: windowd changes none of them,
    // and draws the window in a frame of its own.
    assert_eq!(world.desktop.straight(0), (None, 0));
    let inverted = Filter::of(Kind::Inverted, 100).unwrap();
    for (x, y) in [(0, 0), (1023, 767), (500, 20)] {
        assert_eq!(world.colour(x, y), inverted.color(pattern::colour(6, x, y)), "({x}, {y})");
    }
    let brought = world.card.brought.borrow().last().unwrap().pixels();
    let at = (20 * 1024 + 500) * 4;
    let [red, green, blue] = pattern::colour(6, 500, 20);
    assert_eq!(brought[at..at + 3], [blue, green, red]);
    drop(brought);
    // With the filter off the buffer shows from where it is again.
    set(&mut world, r#"{"colors": {"filter": "inverted", "on": false}}"#);
    assert!(world.desktop.straight(0).0.is_some());
    assert_eq!(world.colour(500, 20), pattern::colour(6, 500, 20));
}

#[test]
fn the_pointer_s_picture_is_filtered_as_much_as_each_pixel_of_it_shows() {
    let mut world = World::one_screen();
    world.point(100, 50);
    world.settle();
    let (side, mut plain) = world.desktop.points_with(0);
    // The arrow is there: some of the picture shows and some does not.
    let shows =
        |pixels: &[u8]| pixels.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] != 0).count();
    assert!(shows(&plain) > 100 && shows(&plain) < (side * side) as usize);
    let before = world.showed();
    set(&mut world, r#"{"colors": {"filter": "inverted"}}"#);
    let showed = world.showed_since(before);
    assert!(showed.iter().any(|showed| showed.pointer), "{showed:?}");
    Filter::of(Kind::Inverted, 100).unwrap().row_with_alpha(&mut plain);
    let (_, filtered) = world.desktop.points_with(0);
    assert!(filtered == plain);
    // A white arrow with a dark edge is a dark arrow with a light one,
    // and what showed nothing shows nothing still.
    assert_eq!(shows(&filtered), shows(&plain));
    let pixels = filtered.as_chunks::<4>().0;
    assert!(pixels.iter().all(|pixel| pixel[..3].iter().all(|part| *part <= pixel[3])));
}

#[test]
fn super_ctrl_c_turns_the_chosen_filter_on_and_off_and_reaches_no_program() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    set(&mut world, r#"{"colors": {"filter": "inverted", "on": false}}"#);
    let plain = world.shows(0).1;
    let inverted = Filter::of(Kind::Inverted, 100).unwrap();
    let filtered = through(&mut world, &inverted);
    assert_eq!(world.desktop.chose(), []);
    turn_colors(&mut world);
    assert!(world.shows(0).1 == filtered);
    let chose = |on: bool| Choice::of("colors", "on", on);
    assert_eq!(world.desktop.chose(), [chose(true)]);
    turn_colors(&mut world);
    assert!(world.shows(0).1 == plain);
    assert_eq!(world.desktop.chose(), [chose(false)]);
    // The program read the two keys that were held, and never the C.
    let last = Heard::Key { code: u32::from(KEY_LEFTMETA), pressed: false };
    let ends = last.clone();
    let heard = world.heard(&program, move |heard| *heard == ends);
    let c = |heard: &Heard| matches!(heard, Heard::Key { code, .. } if *code == u32::from(KEY_C));
    assert!(!heard.iter().any(c), "{heard:?}");
}

#[test]
fn with_no_filter_chosen_the_key_changes_nothing_and_a_notice_says_so() {
    let mut world = World::one_screen();
    let plain = world.shows(0).1;
    turn_colors(&mut world);
    assert_eq!(world.desktop.chose(), []);
    // The notice shows, in the colors it has: nothing is filtered.
    let noticed = world.shows(0).1;
    assert!(noticed != plain);
    let changed = plain.as_chunks::<4>().0.iter().zip(noticed.as_chunks::<4>().0);
    let changed = changed.filter(|(before, after)| before != after).count();
    assert!(changed < 1024 * 768 / 4, "{changed}");
}

/// The color of the pixel (`x`, `y`) of `pixels`, a picture of a
/// screen 1024 wide as [`World::shows`] gives it.
fn at(pixels: &[u8], x: i32, y: i32) -> [u8; 3] {
    let at = ((y * 1024 + x) * 4) as usize;
    [pixels[at + 2], pixels[at + 1], pixels[at]]
}

/// A desktop with a window of 320 by 200 that shows the pattern of
/// seed 7, and where the window's own corner is on the screen.
fn with_window() -> (World, Program, (i32, i32)) {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.settle();
    let (left, top) = middle((320, 200));
    (world, program, (left as i32, top as i32))
}

/// Fails unless the screen shows the window's own pixels `times`
/// larger, each as a square, from the frame's pixel `shift`: every
/// seventh of them that falls on the screen.
pub(super) fn shows_enlarged(world: &mut World, corner: (i32, i32), times: i32, shift: (i32, i32)) {
    let shown = world.shows(0).1;
    let mut looked = 0;
    for (x, y) in (0..200).step_by(7).flat_map(|y| (0..320).step_by(7).map(move |x| (x, y))) {
        let to = ((corner.0 + x) * times - shift.0, (corner.1 + y) * times - shift.1);
        for (column, row) in [to, (to.0 + times - 1, to.1 + times - 1)] {
            if (0..1024).contains(&column) && (0..768).contains(&row) {
                let own = pattern::colour(7, x as u32, y as u32);
                assert_eq!(at(&shown, column, row), own, "({x}, {y}) at ({column}, {row})");
                looked += 1;
            }
        }
    }
    assert!(looked > 200, "{looked}");
}

/// Moves the pointer to the place (`x`, `y`) of the first screen, in
/// points. [`World::point`] puts it at the middle of a pixel, from
/// where a view twice as large begins at the half of one.
pub(super) fn point_to(world: &mut World, x: f64, y: f64) {
    let now = world.now();
    world.desktop.pointed(now, Some(x / 1023.0), Some(y / 767.0));
    world.settle();
}

/// Moves the pointer's tip into the pixel (`x`, `y`) of the first
/// screen, a quarter of the way in: where the lens's box and what it
/// shows are both a whole pixel's.
fn tip_to(world: &mut World, (x, y): (i32, i32)) {
    point_to(world, f64::from(x) + 0.25, f64::from(y) + 0.25);
}

/// The rectangle around everything the card was last told changed.
fn changed_last(world: &World) -> (i32, i32, i32, i32) {
    let showed = world.showed_since(0);
    let damage = &showed.last().unwrap().damage;
    let left = damage.iter().map(|rect| rect.x).min().unwrap_or(0);
    let top = damage.iter().map(|rect| rect.y).min().unwrap_or(0);
    let right = damage.iter().map(|rect| rect.x + rect.width as i32).max().unwrap_or(0);
    let bottom = damage.iter().map(|rect| rect.y + rect.height as i32).max().unwrap_or(0);
    (left, top, right - left, bottom - top)
}

#[test]
fn the_magnifier_shows_the_part_of_the_screen_about_the_pointer_over_all_of_it() {
    let (mut world, _program, corner) = with_window();
    point_to(&mut world, 600.0, 400.0);
    set(&mut world, r#"{"magnifier": {"on": true, "smooth": false}}"#);
    // The pointer stays where it is: at twice the size the view begins
    // half as far from the screen's corner.
    shows_enlarged(&mut world, corner, 2, (600, 400));
    // The arrow is twice its size, its tip 8 across and 4 down.
    assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((592, 396)));
    assert_eq!(changed_last(&world), (0, 0, 1024, 768));
    // A screen that is still draws nothing.
    let before = world.showed();
    world.settle();
    assert_eq!(world.showed(), before);
    // Three times and four times, about the same place.
    set(&mut world, r#"{"magnifier": {"on": true, "percent": 300, "smooth": false}}"#);
    shows_enlarged(&mut world, corner, 3, (1200, 800));
    set(&mut world, r#"{"magnifier": {"on": true, "percent": 400, "smooth": false}}"#);
    shows_enlarged(&mut world, corner, 4, (1800, 1200));
    // Off, the screen is as it was, and so is the pointer.
    set(&mut world, "{}");
    shows_enlarged(&mut world, corner, 1, (0, 0));
    assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((596, 398)));
}

#[test]
fn the_view_follows_the_pointer_at_its_edges_or_keeps_it_in_the_middle() {
    let (mut world, _program, corner) = with_window();
    point_to(&mut world, 600.0, 400.0);
    set(&mut world, r#"{"magnifier": {"on": true, "smooth": false}}"#);
    // Within the view's inner part the pointer moves alone.
    let before = world.showed();
    point_to(&mut world, 700.0, 420.0);
    let showed = world.showed_since(before);
    assert!(showed.iter().all(|showed| showed.damage.is_empty()), "{showed:?}");
    shows_enlarged(&mut world, corner, 2, (600, 400));
    // The pointer shows where the view has its place: 400 to the
    // right of the view's left edge is 800 on the screen.
    assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((800 - 8, 440 - 4)));
    // Past an eighth of the view from its right edge, the view comes
    // along by as much. What is drawn is where the window was and
    // where it is: the ground between is as it was.
    point_to(&mut world, 900.0, 400.0);
    shows_enlarged(&mut world, corner, 2, (904, 400));
    let (left, _, width, _) = changed_last(&world);
    assert!(left == 0 && (640..1024).contains(&width), "{left} {width}");
    // The screen's own edge holds the view.
    point_to(&mut world, 1023.0, 767.0);
    shows_enlarged(&mut world, corner, 2, (1024, 768));
    // In the middle, when the person has it so.
    set(&mut world, r#"{"magnifier": {"on": true, "smooth": false, "pointer": "centered"}}"#);
    point_to(&mut world, 500.0, 380.0);
    shows_enlarged(&mut world, corner, 2, (488, 376));
    assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((512 - 8, 384 - 4)));
}

#[test]
fn a_magnified_screen_shows_no_program_s_buffer_from_where_it_is() {
    let mut world = World::one_screen();
    let program = world.program();
    fills(&mut world, &program, 6);
    world.point(512, 384);
    world.settle();
    assert!(world.desktop.straight(0).0.is_some());
    set(&mut world, r#"{"magnifier": {"on": true, "percent": 1600, "smooth": false}}"#);
    assert_eq!(world.desktop.straight(0), (None, 0));
    // A pixel is sixteen across: the view is 64 by 48 pixels of the
    // window, from (480.47, 360.47).
    for (x, y) in [(0, 0), (15, 15), (16, 0), (1023, 767), (500, 300)] {
        let own = pattern::colour(6, (x + 7688) / 16, (y + 5768) / 16);
        assert_eq!(world.colour(x, y), own, "({x}, {y})");
    }
    // At 100 percent the screen is as it is, and the buffer shows
    // from where it is again.
    set(&mut world, r#"{"magnifier": {"on": true, "percent": 100}}"#);
    assert!(world.desktop.straight(0).0.is_some());
}

/// Fails unless the first screen shows the notice "Backup finished"
/// as it is drawn for a screen at `zoom`, with the corner of its box
/// at the screen's pixel `corner`.
fn shows_notice(world: &mut World, zoom: Zoom, corner: (i32, i32)) {
    let notice = notice("Backup finished");
    let body = [Run::Words(notice.body.as_str())];
    let banner = banner_of(&notice, &body);
    let (theme, letters) = (Theme::basic().zoomed(zoom), Fixed::new());
    let bounds = banner::place(&theme, &letters, &banner).bounds;
    let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
    banner::draw(&theme, &letters, &banner, &mut Canvas::over(bounds, &mut drawn));
    world.shows_drawn((bounds, &drawn), corner, &[], true);
}

#[test]
fn what_is_windowd_s_own_on_a_magnified_screen_is_drawn_for_the_pixels_that_show() {
    let mut world = World::one_screen();
    notify(&mut world, notice("Backup finished"));
    let program = world.program();
    world.ask(&program, |client| client.show_plain(SIZE, SHADE).unwrap());
    world.settle();
    let (corner, _) = placed((1024, 768), SIZE);
    point_to(&mut world, 512.0, 384.0);
    shows_frame(&mut world, 0, Zoom::ONE, corner);
    // Twice and three times as large about the screen's middle, the
    // frame is the one a screen of that zoom shows: its lines are
    // whole pixels and its letters are shaped for their size.
    for times in [2, 3] {
        let percent = times * 100;
        let magnifier = format!(r#"{{"on": true, "percent": {percent}, "smooth": false}}"#);
        set(&mut world, &format!(r#"{{"magnifier": {magnifier}}}"#));
        let from = (512 * (times - 1), 384 * (times - 1));
        let at = (corner.0 * times - from.0, corner.1 * times - from.1);
        shows_frame(&mut world, 0, zoom(f64::from(times)), at);
    }
    // So is a notice, 14 points from the top and the right of the
    // screen: the view is the screen's top right quarter.
    set(&mut world, r#"{"magnifier": {"on": true}}"#);
    point_to(&mut world, 1023.0, 0.0);
    let sizes = Theme::basic().banner;
    let corner = (1024 - sizes.margin - sizes.width, sizes.margin);
    shows_notice(&mut world, zoom(2.0), (corner.0 * 2 - 1024, corner.1 * 2));
    // Off, each is as it was.
    set(&mut world, "{}");
    shows_notice(&mut world, Zoom::ONE, corner);
    let (corner, _) = placed((1024, 768), SIZE);
    shows_frame(&mut world, 0, Zoom::ONE, corner);
}

#[test]
fn a_large_screen_is_magnified_as_far_as_the_magnifier_goes() {
    let mut world = World::new(&[Some((2560, 1440))], false);
    let program = world.program();
    world.show(&program, (320, 200), 5);
    assert_eq!(asks(&mut world, &program, true, None), (2560, 1440));
    world.show(&program, (2560, 1440), 6);
    world.settle();
    let now = world.now();
    world.desktop.pointed(now, Some(1.0), Some(1.0));
    world.settle();
    set(&mut world, r#"{"magnifier": {"on": true, "percent": 1600, "smooth": false}}"#);
    // The pointer is in the screen's far corner, and the view with it:
    // the window's last pixel fills the screen's last sixteen each
    // way, 38,400 pixels from where the window's first would be drawn.
    let (width, pixels) = world.shows(0);
    assert_eq!(width, 2560);
    let shown = |x: usize, y: usize| {
        let at = (y * 2560 + x) * 4;
        [pixels[at + 2], pixels[at + 1], pixels[at]]
    };
    assert_eq!(shown(2559, 1439), pattern::colour(6, 2559, 1439));
    assert_eq!(shown(2544, 1424), pattern::colour(6, 2559, 1439));
    assert_eq!(shown(2543, 1423), pattern::colour(6, 2558, 1438));
    assert_eq!(shown(0, 0), pattern::colour(6, 2400, 1350));
    assert_eq!(shown(15, 15), pattern::colour(6, 2400, 1350));
    assert_eq!(shown(16, 16), pattern::colour(6, 2401, 1351));
}

#[test]
fn the_lens_shows_the_screen_larger_about_the_pointer_s_tip_and_the_rest_as_it_is() {
    for shared in [false, true] {
        let mut world = World::new(&[Some((1024, 768))], shared);
        let program = world.program();
        world.show(&program, (320, 200), 7);
        tip_to(&mut world, (512, 384));
        let plain = world.shows(0).1;
        let lens = r#"{"magnifier": {"on": true, "shape": "lens", "lens": [200, 100],
            "smooth": false}}"#;
        set(&mut world, lens);
        // Fails unless the screen shows the lens of 200 by 100 about
        // the tip in the pixel (`x`, `y`) with its box at `corner`,
        // and is as it was everywhere else.
        let shows_lens = |world: &mut World, (x, y): (i32, i32), corner: (i32, i32)| {
            let shown = world.shows(0).1;
            for (column, row) in (0..768).flat_map(|row| (0..1024).map(move |column| (column, row)))
            {
                let (across, down) = (column - corner.0, row - corner.1);
                let from_edge = across.min(down).min(199 - across).min(99 - down);
                let expected = match from_edge {
                    ..0 => at(&plain, column, row),
                    0 => [0, 0, 0],
                    1 | 2 => [255, 255, 255],
                    // Twice as far from the tip: the pixel 2x of the
                    // enlarged picture is where the tip shows.
                    _ => at(&plain, (column + x) / 2, (row + y) / 2),
                };
                let said = format!("({column}, {row}), shared: {shared}");
                assert_eq!(at(&shown, column, row), expected, "{said}");
            }
        };
        shows_lens(&mut world, (512, 384), (412, 334));
        // Where the pointer goes the lens goes, and what it leaves
        // shows as it was: in each of the pictures the frames are drawn
        // in by turns.
        for to in [(520, 390), (700, 500), (430, 300), (431, 300)] {
            tip_to(&mut world, to);
            shows_lens(&mut world, to, (to.0 - 100, to.1 - 50));
        }
        // At a corner of the screen the box is held on it, and still
        // enlarges about the tip.
        tip_to(&mut world, (5, 760));
        shows_lens(&mut world, (5, 760), (0, 668));
        // With a still pointer and nothing new to show, nothing is
        // drawn.
        let before = world.showed();
        world.settle();
        assert_eq!(world.showed(), before);
        // The pointer is the arrow at twice its size, with its tip at
        // the pointer's true place.
        assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((5 - 8, 760 - 4)));
    }
}

#[test]
fn what_changes_under_the_lens_changes_in_it_and_a_filter_colors_it_once() {
    let (mut world, program, corner) = with_window();
    tip_to(&mut world, (512, 384));
    let lens = r#"{"magnifier": {"on": true, "shape": "lens", "lens": [200, 100],
        "smooth": false}}"#;
    set(&mut world, lens);
    assert_eq!(
        world.colour(512, 384),
        pattern::colour(7, 512 - corner.0 as u32, 384 - corner.1 as u32)
    );
    repaints(&mut world, &program, 0x40);
    assert_eq!(world.colour(512, 384), [0x40; 3]);
    assert_eq!(world.colour(420, 340), [0x40; 3]);
    // The lens is a part of what the screen shows: a filter changes
    // its colors as it does the rest, and its line's.
    let both = r#"{"magnifier": {"on": true, "shape": "lens", "lens": [200, 100],
        "smooth": false}, "colors": {"filter": "inverted"}}"#;
    set(&mut world, both);
    assert_eq!(world.colour(512, 384), [0xbf; 3]);
    assert_eq!(world.colour(413, 384), [0, 0, 0]);
    assert_eq!(world.colour(412, 384), [255, 255, 255]);
    repaints(&mut world, &program, 0x60);
    assert_eq!(world.colour(512, 384), [0x9f; 3]);
    assert_eq!(world.colour(413, 384), [0, 0, 0]);
    tip_to(&mut world, (516, 384));
    assert_eq!(world.colour(417, 384), [0, 0, 0]);
    assert_eq!(world.colour(416, 384), [255, 255, 255]);
    assert_eq!(world.colour(412, 384), [0x9f; 3]);
}

/// Presses the key of `code` with Super held, and with Ctrl too for
/// `ctrl`.
fn super_with(world: &mut World, ctrl: bool, code: u16) {
    world.key(KEY_LEFTMETA, true);
    if ctrl {
        world.key(KEY_LEFTCTRL, true);
    }
    world.tap(code);
    if ctrl {
        world.key(KEY_LEFTCTRL, false);
    }
    world.key(KEY_LEFTMETA, false);
    world.settle();
}

#[test]
fn the_magnifier_s_keys_and_the_wheel_turn_it_on_and_off_and_step_it() {
    let (mut world, _program, corner) = with_window();
    point_to(&mut world, 600.0, 400.0);
    set(&mut world, r#"{"magnifier": {"smooth": false, "step": 50}}"#);
    let chose = |key: &'static str, value: Value| Choice::of("magnifier", key, value);
    // Minus turns nothing on.
    super_with(&mut world, false, KEY_MINUS);
    assert_eq!(world.desktop.chose(), []);
    // Plus turns it on as large as it was set, and then steps.
    super_with(&mut world, false, KEY_EQUAL);
    shows_enlarged(&mut world, corner, 2, (600, 400));
    assert_eq!(world.desktop.chose(), [chose("on", true.into()), chose("percent", 200.into())]);
    super_with(&mut world, false, KEY_EQUAL);
    super_with(&mut world, false, KEY_EQUAL);
    shows_enlarged(&mut world, corner, 3, (1200, 800));
    super_with(&mut world, false, KEY_MINUS);
    super_with(&mut world, false, KEY_MINUS);
    shows_enlarged(&mut world, corner, 2, (600, 400));
    let percents = [250, 300, 250, 200].map(|percent| chose("percent", percent.into()));
    assert_eq!(world.desktop.chose(), percents);
    // The wheel with Super held steps it too: away from the person is
    // more.
    world.key(KEY_LEFTMETA, true);
    for _ in 0..2 {
        let now = world.now();
        world.desktop.wheel(now, 120, 0);
    }
    world.key(KEY_LEFTMETA, false);
    world.settle();
    shows_enlarged(&mut world, corner, 3, (1200, 800));
    world.desktop.chose();
    // Super+Ctrl+M makes it a lens, and the whole screen again.
    super_with(&mut world, true, KEY_M);
    assert_eq!(world.desktop.chose(), [chose("shape", "lens".into())]);
    assert_eq!(world.colour(0, 0), crate::screens::BACKGROUND);
    super_with(&mut world, true, KEY_M);
    assert_eq!(world.desktop.chose(), [chose("shape", "screen".into())]);
    shows_enlarged(&mut world, corner, 3, (1200, 800));
    // Super+Esc turns it off, and keeps how large it was.
    super_with(&mut world, false, KEY_ESC);
    shows_enlarged(&mut world, corner, 1, (0, 0));
    assert_eq!(world.desktop.chose(), [chose("on", false.into())]);
    super_with(&mut world, false, KEY_ESC);
    super_with(&mut world, true, KEY_M);
    assert_eq!(world.desktop.chose(), []);
    super_with(&mut world, false, KEY_EQUAL);
    shows_enlarged(&mut world, corner, 3, (1200, 800));
}

#[test]
fn the_view_goes_to_the_menu_that_takes_the_keys_and_to_where_a_program_says_its_cursor_is() {
    let (mut world, program, corner) = with_window();
    world.ask(&program, |client| client.describe().unwrap());
    // The pointer is at the screen's far corner, and the view with it.
    world.point(1023, 767);
    world.settle();
    assert!(!world.ask(&program, |client| client.wants_spot().unwrap()));
    set(&mut world, r#"{"magnifier": {"on": true, "percent": 400, "smooth": false}}"#);
    assert!(world.ask(&program, |client| client.wants_spot().unwrap()));
    let far = world.shows(0).1;
    // The program says where its text cursor is: the view goes there,
    // with the cursor in its middle, and the pointer stays where it
    // is, off the part that shows.
    let caret = (40, 60, 2, 16);
    world.ask(&program, move |client| client.spot(Spot::Caret, caret).unwrap());
    world.settle();
    let middle = (corner.0 + 41, corner.1 + 68);
    shows_enlarged(&mut world, corner, 4, ((middle.0 - 128) * 4, (middle.1 - 96) * 4));
    // The same place again moves nothing, and the pointer takes the
    // view back when it moves.
    let before = world.showed();
    world.ask(&program, move |client| client.spot(Spot::Caret, caret).unwrap());
    world.settle();
    assert_eq!(world.showed(), before);
    world.point(1022, 767);
    world.settle();
    assert!(world.shows(0).1 == far);
    // The window's menu takes the keys: the view shows it.
    world.chord(KEY_LEFTALT, KEY_SPACE);
    world.settle();
    assert!(world.shows(0).1 != far);
    assert_ne!(changed_last(&world).2, 0);
    // With the magnifier off, or as a lens, no program is asked.
    set(&mut world, r#"{"magnifier": {"on": true, "shape": "lens"}}"#);
    assert!(!world.ask(&program, |client| client.wants_spot().unwrap()));
}

#[test]
fn larger_bars_and_words_are_the_theme_s_a_third_and_two_thirds_larger() {
    let mut world = World::one_screen();
    let program = world.program();
    world.ask(&program, |client| client.show_plain(SIZE, SHADE).unwrap());
    world.settle();
    // The frame's corner stays where it is, and the frame is laid out
    // and drawn from the theme at that size.
    let (corner, _) = placed((1024, 768), SIZE);
    for size in [theme::Size::Larger, theme::Size::Largest, theme::Size::Normal] {
        dress(&mut world, Looks { size, ..Looks::default() });
        let theme = Theme::basic().sized(size);
        let surface = (SIZE.0 as i32, SIZE.1 as i32);
        let layout = Layout::of(&theme, surface, Shape::Normal, Bar::Full, None);
        let bounds = layout.bounds();
        let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
        let canvas = &mut Canvas::over(bounds, &mut drawn);
        window_frame::draw::frame(&theme, &Fixed::new(), &layout, &look(true), canvas);
        world.shows_drawn((bounds, &drawn), corner, &[layout.content], true);
        let own = (corner.0 + layout.content.x, corner.1 + layout.content.y);
        assert_eq!(world.colour(own.0 as u32, own.1 as u32), [SHADE; 3], "{size:?}");
    }
}

/// Presses the key of `code` with Ctrl and Alt held.
fn ctrl_alt(world: &mut World, code: u16) {
    world.key(KEY_LEFTCTRL, true);
    world.chord(KEY_LEFTALT, code);
    world.key(KEY_LEFTCTRL, false);
    world.settle();
}

#[test]
fn ctrl_alt_plus_and_minus_make_everything_on_the_pointer_s_screen_larger_or_smaller() {
    let mut world = World::one_screen();
    notify(&mut world, notice("Backup finished"));
    let program = world.program();
    world.ask(&program, |client| client.show_plain(SIZE, SHADE).unwrap());
    world.settle();
    let scale = |number: f64| {
        let entry = Some("virtio0/0".to_owned());
        vec![Choice { entry, ..Choice::of("screens", "scale", number) }]
    };
    // The notice is a margin from the top and the right of the
    // screen's points, of which a screen of 1024 pixels has so many.
    let shows = |world: &mut World, number: f64, across: i32| {
        let (sizes, zoom) = (Theme::basic().banner, zoom(number));
        let corner = (across - sizes.margin - sizes.width, sizes.margin);
        shows_notice(world, zoom, pixels(zoom, corner));
    };
    // No screen is smaller than its pixels.
    ctrl_alt(&mut world, KEY_MINUS);
    assert_eq!(world.desktop.chose(), []);
    shows(&mut world, 1.0, 1024);
    // A quarter at a time, and the program is told as of any scale.
    ctrl_alt(&mut world, KEY_EQUAL);
    assert_eq!(world.desktop.chose(), scale(1.25));
    shows(&mut world, 1.25, 820);
    let told = world.ask(&program, |client| {
        client.caught_up().unwrap();
        client.screens()
    });
    assert_eq!(told[0].scale, 2);
    ctrl_alt(&mut world, KEY_EQUAL);
    assert_eq!(world.desktop.chose(), scale(1.5));
    shows(&mut world, 1.5, 683);
    // Up to three times, and no further.
    for _ in 0..8 {
        ctrl_alt(&mut world, KEY_EQUAL);
    }
    let chose = world.desktop.chose();
    assert_eq!(chose.len(), 6, "{chose:?}");
    assert_eq!(chose[5..], scale(3.0));
    ctrl_alt(&mut world, KEY_MINUS);
    assert_eq!(world.desktop.chose(), scale(2.75));
}

#[test]
fn a_screen_made_larger_and_as_it_was_again_has_its_window_where_it_was() {
    let mut world = World::one_screen();
    let program = world.program();
    world.ask(&program, |client| client.show_plain(SIZE, SHADE).unwrap());
    world.settle();
    // The first of the window's own pixels, with the frame's above
    // and left of it.
    let (x, y) = middle(SIZE);
    let own = world.colour(x, y);
    let there = |world: &mut World| {
        world.colour(x, y) == own && world.colour(x - 1, y) != own && world.colour(x, y - 1) != own
    };
    assert!(there(&mut world));
    // Two steps up and two down: the places between are rounded to
    // whole points of a screen of fewer, and the way back is reckoned
    // from where the window was.
    for code in [KEY_EQUAL, KEY_EQUAL, KEY_MINUS, KEY_MINUS] {
        ctrl_alt(&mut world, code);
    }
    world.ask(&program, |client| client.caught_up().unwrap());
    world.settle();
    assert!(there(&mut world), "the window is not where it was");
}

#[test]
fn the_scale_s_keys_change_a_screen_the_magnifier_shows_a_part_of() {
    let mut world = World::one_screen();
    notify(&mut world, notice("Backup finished"));
    set(&mut world, r#"{"magnifier": {"on": true}}"#);
    point_to(&mut world, 1023.0, 0.0);
    // At a scale of two the screen is 512 points across, and its top
    // right quarter shows at four pixels a point.
    for _ in 0..4 {
        ctrl_alt(&mut world, KEY_EQUAL);
    }
    point_to(&mut world, 1023.0, 0.0);
    let sizes = Theme::basic().banner;
    let corner = (512 - sizes.margin - sizes.width, sizes.margin);
    shows_notice(&mut world, zoom(4.0), (corner.0 * 4 - 1024, corner.1 * 4));
    // Back at one, it is the quarter it was.
    for _ in 0..4 {
        ctrl_alt(&mut world, KEY_MINUS);
    }
    point_to(&mut world, 1023.0, 0.0);
    let corner = (1024 - sizes.margin - sizes.width, sizes.margin);
    shows_notice(&mut world, zoom(2.0), (corner.0 * 2 - 1024, corner.1 * 2));
}

#[test]
fn ctrl_tapped_alone_shows_rings_about_the_pointer_for_a_moment_when_the_person_asked() {
    let (mut world, _program, _) = with_window();
    let tip = (100, 100);
    world.point(tip.0, tip.1);
    world.settle();
    let tap_ctrl = |world: &mut World| {
        world.key(KEY_LEFTCTRL, true);
        world.key(KEY_LEFTCTRL, false);
    };
    // What a few frames show after a tap, if any differs from `before`.
    let soon_after = |world: &mut World, before: &[u8]| {
        (0..50).find_map(|_| {
            world.turn();
            let shows = world.shows(0).1;
            (shows != before).then_some(shows)
        })
    };
    // Off, as it is unless the person turns it on, a tap shows nothing.
    let before = world.shows(0).1;
    tap_ctrl(&mut world);
    assert_eq!(soon_after(&mut world, &before), None);
    set(&mut world, r#"{"pointer": {"locate": true}}"#);
    world.settle();
    let before = world.shows(0).1;
    tap_ctrl(&mut world);
    let shows = soon_after(&mut world, &before).expect("the rings show");
    // They show about the tip, no further from it than they start.
    let changed: Vec<(i32, i32)> = (0..768)
        .flat_map(|y| (0..1024).map(move |x| (x, y)))
        .filter(|&(x, y)| at(&shows, x, y) != at(&before, x, y))
        .collect();
    assert!(changed.len() > 100, "{}", changed.len());
    let near = |(x, y): &(i32, i32)| (x - tip.0).abs() <= 68 && (y - tip.1).abs() <= 68;
    assert!(changed.iter().all(near), "{:?}", changed.iter().find(|place| !near(place)));
    // Then they are gone, and the screen is as it was.
    world.settle();
    assert!(world.shows(0).1 == before);
    // Ctrl held for another key shows nothing, nor for a scroll of the
    // touchpad.
    world.chord(KEY_LEFTCTRL, KEY_C);
    assert_eq!(soon_after(&mut world, &before), None);
    world.key(KEY_LEFTCTRL, true);
    let now = world.now();
    world.desktop.scrolled(now, AxisSource::Finger, 0.0, 6.0);
    world.key(KEY_LEFTCTRL, false);
    assert_eq!(soon_after(&mut world, &before), None);
    // With sticky keys on, the tap holds Ctrl for the next key and
    // shows where the pointer is too.
    set(&mut world, r#"{"pointer": {"locate": true}, "keyboard": {"sticky_keys": true}}"#);
    world.settle();
    let before = world.shows(0).1;
    tap_ctrl(&mut world);
    assert!(soon_after(&mut world, &before).is_some(), "the rings show with sticky keys");
}
