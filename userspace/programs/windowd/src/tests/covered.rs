// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the keyboard on the screen covers of a window is told to that
//! window's program (`dukovo_title_bar_v1`'s `covered`). A rectangle of
//! the test's stands in for the keyboard.

use smithay::utils::{Logical, Rectangle};

use super::*;

const SIZE: (u32, u32) = (320, 160);

/// A keyboard from 100 rows below the top of a window of [`SIZE`] that is in
/// the middle, to the foot of the screen.
fn keyboard() -> Option<Rectangle<i32, Logical>> {
    let (_, top) = middle(SIZE);
    Some(Rectangle::new((0, top as i32 + 100).into(), (1024, 768).into()))
}

/// A window of `seed` with a title bar object of the protocol's `version`.
fn window(world: &mut World, seed: u32, version: u32) -> Program {
    let program = world.program();
    world.show(&program, SIZE, seed);
    world.ask(&program, move |client| {
        client.speak_title_bars_of(version);
        client.hint(|_| Ok(())).unwrap();
    });
    world.settle();
    program
}

fn covered(world: &mut World, program: &Program) -> Option<(i32, i32, i32, i32)> {
    world.settle();
    world.ask(program, |client| client.covered().unwrap())
}

#[test]
fn the_window_the_person_works_in_hears_what_the_keyboard_covers_and_that_it_left() {
    let mut world = World::one_screen();
    let typed = window(&mut world, 7, 6);
    assert_eq!(covered(&mut world, &typed), None);
    world.desktop.set_keyboard_cover(keyboard());
    assert_eq!(covered(&mut world, &typed), Some((0, 100, 320, 60)));
    world.desktop.set_keyboard_cover(None);
    assert_eq!(covered(&mut world, &typed), Some((0, 0, 0, 0)));
}

#[test]
fn a_window_that_is_not_worked_in_learns_nothing_of_where_the_keyboard_is() {
    let mut world = World::one_screen();
    let behind = window(&mut world, 7, 6);
    let front = window(&mut world, 8, 6);
    world.desktop.set_keyboard_cover(keyboard());
    assert_eq!(covered(&mut world, &behind), None);
    assert!(covered(&mut world, &front).is_some_and(|(_, _, width, height)| width * height > 0));
}

#[test]
fn a_program_of_an_older_version_is_not_told() {
    let mut world = World::one_screen();
    let old = window(&mut world, 7, 5);
    world.desktop.set_keyboard_cover(keyboard());
    assert_eq!(covered(&mut world, &old), None);
}

/// The colour of the popup of `seed` at its corner, where it is `at` from the
/// corner of a window of [`SIZE`] in the middle.
fn popup_shows(world: &mut World, seed: u32, at: (i32, i32)) -> bool {
    world.settle();
    let (left, top) = middle(SIZE);
    let (x, y) = (left as i32 + at.0, top as i32 + at.1);
    world.colour(x as u32 + 3, y as u32 + 3) == pattern::colour(seed, 3, 3)
}

#[test]
fn a_popup_of_the_window_worked_in_opens_above_the_keyboard_and_that_of_another_as_asked() {
    let mut world = World::one_screen();
    let program = window(&mut world, 7, 6);
    world.ask(&program, Client::slide_popups);
    world.ask(&program, |client| client.popup((60, 40), (-70, 90), 9, false)).unwrap();
    assert!(popup_shows(&mut world, 9, (-70, 90)));
    world.ask(&program, Client::end_popup).unwrap();
    world.desktop.set_keyboard_cover(keyboard());
    world.ask(&program, |client| client.popup((60, 40), (-70, 90), 9, false)).unwrap();
    assert!(popup_shows(&mut world, 9, (-70, 60)), "all of it is above");
    world.ask(&program, Client::end_popup).unwrap();
    // The person goes to another window: the first learns nothing of where
    // the keyboard is.
    let _worked_in = window(&mut world, 8, 6);
    world.ask(&program, |client| client.popup((60, 40), (-70, 90), 9, false)).unwrap();
    assert!(popup_shows(&mut world, 9, (-70, 90)));
}

#[test]
fn a_dialog_goes_above_the_keyboard_and_back_once_that_left() {
    let mut world = World::one_screen();
    let program = window(&mut world, 7, 6);
    let dialog = (200, 140);
    world.ask(&program, move |client| client.dialog(dialog, 30, None, true)).unwrap();
    world.settle();
    let (left, top) = middle(SIZE);
    let x = left + (SIZE.0 - dialog.0) / 2;
    let shows = |world: &mut World, y: u32| {
        world.settle();
        world.colour(x + 100, y + 70) == pattern::colour(30, 100, 70)
    };
    assert!(shows(&mut world, top));
    world.desktop.set_keyboard_cover(keyboard());
    assert!(shows(&mut world, top - 40), "its last row is the last above the keyboard");
    // One that covers the whole desktop leaves nowhere to go.
    world.desktop.set_keyboard_cover(Some(Rectangle::new((0, 0).into(), (4000, 4000).into())));
    assert!(shows(&mut world, top));
    world.desktop.set_keyboard_cover(keyboard());
    world.desktop.set_keyboard_cover(None);
    assert!(shows(&mut world, top));
}
