// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens' desktops that go together (windowd.json(5),
//! `windows.desktops_together`): every screen goes to the same place of its
//! own row, by whatever way one of them does.

use input::abi::{KEY_D, KEY_F4, KEY_LEFT, KEY_RIGHT};

use super::World;
use super::desks::{SUPER_CTRL, chord};
use super::desktopd::{Desktopd, titled};
use super::moving::{frames, is_at_rest, press};
use super::screens::{set, to_second};

const TOGETHER: &str = r#"{"windows": {"desktops_together": true}}"#;

/// The same on a desktop that moves.
const MOVES: &str = r#"{"windows": {"desktops_together": true}, "look": {"motion": "full"}}"#;
const MOVES_ALONE: &str = r#"{"look": {"motion": "full"}}"#;

/// A desktop of two screens with `first` and `second` desktops, all of which
/// show their first.
fn with(first: usize, second: usize) -> World {
    let mut world = World::new(&[Some((1024, 768)), Some((1024, 768))], false);
    for (at, count) in [first, second].into_iter().enumerate() {
        if at == 1 {
            to_second(&mut world);
        }
        (1..count).for_each(|_| chord(&mut world, &SUPER_CTRL, KEY_D));
        (1..count).for_each(|_| chord(&mut world, &SUPER_CTRL, KEY_LEFT));
    }
    world.point(500, 400);
    world.settle();
    assert_eq!(places(&mut world), [(0, first), (0, second)]);
    world
}

/// The place of the desktop that shows on each screen, and how many it has.
fn places(world: &mut World) -> Vec<(usize, usize)> {
    let windows = &world.desktop.shell().windows;
    let row = |name: &str| windows.desks().row(name);
    let screens = windows.screens();
    screens.iter().map(|(name, _)| (row(name).shown(), row(name).count())).collect()
}

/// The name of the screen at place `at`.
fn name(world: &mut World, at: usize) -> String {
    world.desktop.shell().windows.screens()[at].0.clone()
}

#[test]
fn the_other_screen_goes_to_the_same_place_or_to_its_last_and_gets_no_desktop() {
    let mut world = with(4, 2);
    set(&mut world, TOGETHER);
    assert_eq!(places(&mut world), [(0, 4), (0, 2)], "nothing went anywhere yet");
    for (key, first, second) in
        [(KEY_RIGHT, 1, 1), (KEY_RIGHT, 2, 1), (KEY_RIGHT, 3, 1), (KEY_LEFT, 2, 1)]
    {
        chord(&mut world, &SUPER_CTRL, key);
        assert_eq!(places(&mut world), [(first, 4), (second, 2)]);
    }
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    assert_eq!(places(&mut world), [(0, 4), (0, 2)]);
    // A desktop that is made is the one screen's, and the other goes along
    // as far as it has any.
    chord(&mut world, &SUPER_CTRL, KEY_D);
    let [(shown, 5), (other, 2)] = places(&mut world)[..] else { panic!("others came") };
    assert_eq!(other, shown.min(1));
    chord(&mut world, &SUPER_CTRL, KEY_F4);
    let [(shown, 4), (other, 2)] = places(&mut world)[..] else { panic!("others went") };
    assert_eq!(other, shown.min(1));
}

#[test]
fn turned_on_it_moves_nothing_and_turned_off_each_goes_alone_again() {
    let mut world = with(3, 3);
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    assert_eq!(places(&mut world), [(1, 3), (0, 3)]);
    set(&mut world, TOGETHER);
    assert_eq!(places(&mut world), [(1, 3), (0, 3)]);
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    assert_eq!(places(&mut world), [(2, 3), (2, 3)]);
    set(&mut world, "{}");
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    assert_eq!(places(&mut world), [(1, 3), (2, 3)]);
}

#[test]
fn a_window_that_is_gone_to_and_what_desktopd_asks_for_take_the_other_screen_along() {
    let mut world = with(3, 3);
    let _program = titled(&mut world, "One");
    let window = world.desktop.shell().windows.opened()[0].window.clone();
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    set(&mut world, TOGETHER);
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    assert_eq!(places(&mut world), [(2, 3), (2, 3)]);
    let shell = world.desktop.shell_mut();
    shell.go_to(&window);
    shell.changed.windows = true;
    world.settle();
    assert_eq!(places(&mut world), [(0, 3), (0, 3)]);
    let desktopd = Desktopd::on(&mut world);
    let outputs = world.ask(&desktopd.program, |client| client.outputs());
    let serial = desktopd.serial(&mut world);
    desktopd.windows.show_desktop(&outputs[1], 2, serial).unwrap();
    desktopd.told(&mut world);
    assert_eq!(places(&mut world), [(2, 3), (2, 3)]);
}

#[test]
fn the_slides_run_at_once_and_a_screen_with_no_other_desktop_has_none() {
    let mut world = with(2, 2);
    set(&mut world, MOVES);
    let [first, second] = [0, 1].map(|at| name(&mut world, at));
    press(&mut world, &SUPER_CTRL, KEY_RIGHT);
    let slides = &world.desktop.shell().windows.views.slides;
    assert!(slides.lives(&first) && slides.lives(&second));
    frames(&mut world);
    is_at_rest(&mut world);
    assert_eq!(places(&mut world), [(1, 2), (1, 2)]);
    let mut world = with(2, 1);
    set(&mut world, MOVES);
    press(&mut world, &SUPER_CTRL, KEY_RIGHT);
    let slides = &world.desktop.shell().windows.views.slides;
    assert!(slides.lives(&first) && !slides.lives(&second));
}

#[test]
fn fingers_take_the_other_screen_along_on_or_back() {
    for on in [true, false] {
        let mut world = with(3, 2);
        set(&mut world, MOVES);
        let [first, second] = [0, 1].map(|at| name(&mut world, at));
        let shell = world.desktop.shell_mut();
        shell.follow_desks(&first, 0.4);
        let slides = &shell.windows.views.slides;
        assert!(slides.lives(&first) && slides.lives(&second));
        shell.let_go_of_desks(&first, on);
        frames(&mut world);
        is_at_rest(&mut world);
        let place = usize::from(on);
        assert_eq!(places(&mut world), [(place, 3), (place, 2)], "{on}");
    }
    // One that has no more desktops that way stays where it is.
    let mut world = with(3, 1);
    set(&mut world, MOVES);
    let [first, second] = [0, 1].map(|at| name(&mut world, at));
    world.desktop.shell_mut().follow_desks(&first, 0.4);
    assert!(!world.desktop.shell().windows.views.slides.lives(&second));
}

#[test]
fn desktops_that_go_alone_from_the_middle_of_a_swipe_on_leave_none_between_two() {
    for on in [true, false] {
        let mut world = with(2, 2);
        set(&mut world, MOVES);
        let first = name(&mut world, 0);
        world.desktop.shell_mut().follow_desks(&first, 0.4);
        world.settle();
        set(&mut world, MOVES_ALONE);
        world.desktop.shell_mut().let_go_of_desks(&first, on);
        frames(&mut world);
        is_at_rest(&mut world);
        assert_eq!(places(&mut world), [(usize::from(on), 2), (0, 2)], "{on}");
        // Turned on in the middle, the other comes with the end of it.
        let mut world = with(2, 2);
        set(&mut world, MOVES_ALONE);
        world.desktop.shell_mut().follow_desks(&first, 0.4);
        world.settle();
        set(&mut world, MOVES);
        world.desktop.shell_mut().let_go_of_desks(&first, on);
        frames(&mut world);
        is_at_rest(&mut world);
        assert_eq!(places(&mut world), [(usize::from(on), 2); 2], "{on}");
    }
}
