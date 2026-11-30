// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's aids for seeing: a color filter over everything the
//! screens show (ADR 0887).

use display_pattern::pattern;
use input::abi::{KEY_C, KEY_LEFTCTRL, KEY_LEFTMETA};
use serde_json::Value;
use window_test::Heard;

use super::direct::fills;
use super::{Program, World};
use crate::filter::{Filter, Kind};
use crate::settings::{Choice, Looks, Settings};

/// Has the desktop be as the settings file of `text` says, with
/// nothing fading as on every desktop of the tests.
fn set(world: &mut World, text: &str) {
    let look = Looks { still: true, ..Looks::default() };
    let mut settings = Settings { look, ..Settings::default() };
    let wrong = settings.lay("windowd.json", text);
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
    let chose = |on: bool| Choice { group: "colors", key: "on", value: Value::Bool(on) };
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
