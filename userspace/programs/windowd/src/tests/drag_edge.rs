// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A drag held at a screen's edge, which brings the desktop beside the one
//! that shows (ADR 1227).

use input::abi::{BTN_LEFT, KEY_D, KEY_LEFT};
use window_test::{Client, Heard, KINDS};

use super::desks::{SUPER_CTRL, chord};
use super::{Program, World, middle};
use crate::clients::Kind;
use crate::drag_edge::{HOLDS_NS, Side};
use crate::screens::BACKGROUND;

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

/// Which desktop of the first screen shows.
fn shown(world: &mut World) -> usize {
    let windows = &world.desktop.shell().windows;
    windows.desks().row(&windows.screens()[0].0).shown()
}

/// Turns until `ns` have passed.
fn pass(world: &mut World, ns: u64) {
    let until = world.now() + ns;
    while world.now() < until {
        world.turn();
    }
}

/// A window on each of `desks` desktops, the first of which shows, and the
/// drag of its program under way.
fn drags_among(world: &mut World, desks: u32) -> Vec<Program> {
    let mut programs = Vec::new();
    for desk in 0..desks {
        if desk > 0 {
            chord(world, &SUPER_CTRL, KEY_D);
        }
        let program = world.window_of(Kind::Own, 5 + desk);
        world.ask(&program, Client::keep_drops);
        programs.push(program);
    }
    for _ in 1..desks {
        chord(world, &SUPER_CTRL, KEY_LEFT);
    }
    let (left, top) = middle(SIZE);
    world.drags_as(&programs[0], (left + 4, top + 100), (&KINDS, None));
    world.settle();
    programs
}

#[test]
fn a_drag_held_at_the_screens_edge_goes_to_the_desktop_beside() {
    let mut world = World::one_screen();
    let programs = drags_among(&mut world, 3);
    world.point(1023, 400);
    pass(&mut world, HOLDS_NS - 50_000_000);
    assert_eq!(shown(&mut world), 0);
    pass(&mut world, 100_000_000);
    assert_eq!(shown(&mut world), 1);
    // Held on, the next comes after as long again, and that is the last.
    pass(&mut world, HOLDS_NS - 100_000_000);
    assert_eq!(shown(&mut world), 1);
    pass(&mut world, 100_000_000);
    assert_eq!(shown(&mut world), 2);
    pass(&mut world, 2 * HOLDS_NS);
    assert_eq!(shown(&mut world), 2);
    // The drag goes on there, and back.
    let onto = |world: &mut World, program: &Program| {
        // Where each window is, whichever step down and right it has.
        let (left, top) = middle(SIZE);
        world.point(left as i32 + 150, top as i32 + 150);
        world.settle();
        let heard = world.next_of_drag(program);
        assert!(matches!(heard, Heard::DragEnter(..)), "{heard:?}");
    };
    onto(&mut world, &programs[2]);
    world.point(0, 400);
    pass(&mut world, HOLDS_NS + 50_000_000);
    assert_eq!(shown(&mut world), 1);
    onto(&mut world, &programs[1]);
    world.button(BTN_LEFT, false);
    world.settle();
    assert!(world.told(&programs[1]).contains(&Heard::Dropped));
}

#[test]
fn a_ring_shows_at_an_edge_with_a_desktop_beyond_and_goes_with_the_drag() {
    let mut world = World::one_screen();
    let _programs = drags_among(&mut world, 2);
    // Where the ring's ground is, between its line and the arrow.
    let at_ring = |world: &mut World, x: u32| world.colour(x, 400 - 30 - 9);
    // No desktop is before the first.
    world.point(0, 400);
    pass(&mut world, 100_000_000);
    assert_eq!(at_ring(&mut world, 30), BACKGROUND);
    world.point(1023, 400);
    pass(&mut world, 100_000_000);
    assert_ne!(at_ring(&mut world, 1024 - 30), BACKGROUND);
    world.point(1000, 600);
    pass(&mut world, 100_000_000);
    assert_eq!(at_ring(&mut world, 1024 - 30), BACKGROUND);
    world.point(1023, 400);
    pass(&mut world, 100_000_000);
    assert_ne!(at_ring(&mut world, 1024 - 30), BACKGROUND);
    world.button(BTN_LEFT, false);
    world.settle();
    assert_eq!(at_ring(&mut world, 1024 - 30), BACKGROUND);
    // The pointer alone brings no desktop.
    pass(&mut world, 2 * HOLDS_NS);
    assert_eq!(shown(&mut world), 0);
}

#[test]
fn an_edge_that_another_screen_lies_beyond_lets_the_drag_through() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let _programs = drags_among(&mut world, 2);
    let edge = |world: &mut World, x: i32, y: i32| {
        world.point(x, y);
        world.desktop.shell().drag_at_edge().map(|(_, side)| side)
    };
    assert_eq!(edge(&mut world, 1023, 400), None);
    // The second screen is less high than the first.
    assert_eq!(edge(&mut world, 1023, 700), Some(Side::Right));
    // It has one desktop alone.
    assert_eq!(edge(&mut world, 1823, 400), None);
}
