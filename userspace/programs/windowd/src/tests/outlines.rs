// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Peeking at one window, and looking through all of them: what is seen of
//! the windows, for how long the change fades, and what ends it.

use display_pattern::pattern;
use input::abi::{KEY_D, KEY_LEFT};
use window_frame::{Colour, Rect, Theme, shown_over};
use window_protocols::shell::state;

use super::desks::SUPER_CTRL;
use super::desktopd::Desktopd;
use super::moving::{SIZE, Shot, frames, is_about, is_at_rest, own_corner, press, titled_at};
use super::screens::to_second;
use super::{Program, World, framed};
use crate::screens::BACKGROUND;

/// Where the frames of the two windows have their corners: the second lies
/// over a part of the first.
const ONE: (i32, i32) = (100, 100);
const TWO: (i32, i32) = (250, 200);

/// A place that only the first window covers, one that both do, and one that
/// only the second does.
const FIRST: (i32, i32) = (150, 180);
const BOTH: (i32, i32) = (300, 280);
const SECOND: (i32, i32) = (500, 380);

/// Two windows and a desktopd that knows them: the first's program and
/// number, and the second's.
struct Two {
    world: World,
    programs: [Program; 2],
    ids: [u64; 2],
    desktopd: Desktopd,
}

impl Two {
    fn new() -> Two {
        let mut world = World::one_screen();
        let programs = [titled_at(&mut world, ONE, 7, "One"), titled_at(&mut world, TWO, 8, "Two")];
        let desktopd = Desktopd::on(&mut world);
        let list = desktopd.list(&mut world);
        let id = |title| list.windows.iter().find(|window| window.title == title).unwrap().id;
        let ids = [id("One"), id("Two")];
        Two { world, programs, ids, desktopd }
    }

    /// Peeks at the window at place `at`, or `on` not, no more.
    fn peek(&mut self, at: usize, on: bool) -> Shot {
        self.desktopd.windows.peek(self.ids[at], on).unwrap();
        self.desktopd.catches_up(&mut self.world);
        self.shot()
    }

    fn look_through(&mut self, on: bool) -> Shot {
        let output = self.world.ask(&self.desktopd.program, |client| client.outputs()[0].clone());
        self.desktopd.windows.look_through(&output, on).unwrap();
        self.desktopd.catches_up(&mut self.world);
        self.shot()
    }

    fn shot(&mut self) -> Shot {
        Shot::of(&mut self.world, 0)
    }
}

/// What the pixel `at` of the window of `seed` with its frame at `corner`
/// has.
fn own(corner: (i32, i32), at: (i32, i32), seed: u32) -> [u8; 3] {
    let own = own_corner(corner);
    pattern::colour(seed, (at.0 - own.0) as u32, (at.1 - own.1) as u32)
}

/// `under` with `color`, which covers `cover` 255ths of it, over it.
fn over(color: Colour, cover: u8, under: [u8; 3]) -> [u8; 3] {
    let part = |part: u8| ((u32::from(part) * u32::from(cover) + 127) / 255) as u8;
    shown_over([part(color.blue), part(color.green), part(color.red), cover], under)
}

/// Whether `one` and `other` differ by what rounding does alone.
fn near(one: [u8; 3], other: [u8; 3]) -> bool {
    one.iter().zip(other).all(|(one, other)| one.abs_diff(other) <= 2)
}

/// The fill of an outline over the desktop's own color.
fn fill() -> [u8; 3] {
    over(Colour::WHITE, 26, BACKGROUND)
}

#[test]
fn a_window_that_is_peeked_at_shows_in_front_and_the_others_are_outlines() {
    let mut two = Two::new();
    let before = two.shot();
    let shot = two.peek(0, true);
    assert_eq!(shot.at(FIRST.0, FIRST.1), own(ONE, FIRST, 7));
    assert_eq!(shot.at(BOTH.0, BOTH.1), own(ONE, BOTH, 7));
    assert!(near(shot.at(SECOND.0, SECOND.1), fill()), "{:?}", shot.at(SECOND.0, SECOND.1));
    // Peeking at the other takes its place.
    let shot = two.peek(1, true);
    assert_eq!(shot.at(BOTH.0, BOTH.1), own(TWO, BOTH, 8));
    assert!(near(shot.at(FIRST.0, FIRST.1), fill()));
    assert_eq!(before, two.peek(1, false));
    is_at_rest(&mut two.world);
}

#[test]
fn a_minimized_window_that_is_peeked_at_shows_where_it_was_and_stays_minimized() {
    let mut two = Two::new();
    two.world.ask(&two.programs[0], |client| client.minimize().unwrap());
    two.world.settle();
    let before = two.shot();
    let shot = two.peek(0, true);
    assert_eq!(shot.at(BOTH.0, BOTH.1), own(ONE, BOTH, 7));
    let list = two.desktopd.list(&mut two.world);
    let peeked = list.windows.iter().find(|window| window.id == two.ids[0]).unwrap();
    assert!(peeked.is(state::MINIMIZED) && !peeked.active());
    assert_eq!(before, two.peek(0, false));
}

#[test]
fn a_peek_gives_no_keyboard_and_changes_no_order() {
    let mut two = Two::new();
    let order = two.world.desktop.titles_shown();
    let batches = two.desktopd.windows.batches();
    two.peek(0, true);
    assert!(!super::desks::active(&mut two.world, &two.programs[0]));
    assert!(super::desks::active(&mut two.world, &two.programs[1]));
    two.peek(0, false);
    assert_eq!(two.world.desktop.titles_shown(), order);
    // Nothing about the windows is another: desktopd is told nothing.
    assert_eq!(two.desktopd.windows.batches(), batches);
}

#[test]
fn through_the_windows_the_desktop_shows_and_each_is_a_rounded_outline() {
    let mut two = Two::new();
    let before = two.shot();
    let shot = two.look_through(true);
    let (layout, _) = framed(SIZE);
    let line = Theme::basic().panel.line;
    for corner in [ONE, TWO] {
        // On this row neither lies over the other's edge.
        let row = corner.1 + layout.frame.h - 40;
        let edge = shot.at(corner.0, row);
        assert!(near(edge, over(line, 153, fill())), "{edge:?}");
        // The line is one point wide, and the corner is round.
        assert!(near(shot.at(corner.0 + 1, row), fill()));
        assert_eq!(shot.at(corner.0 - 1, row), BACKGROUND);
    }
    assert_eq!(shot.at(ONE.0, ONE.1), BACKGROUND);
    // Where two lie over one another, both are seen.
    let twice = over(Colour::WHITE, 26, fill());
    assert!(near(shot.at(BOTH.0, BOTH.1), twice));
    assert!(shot.is_bare(Rect::new(700, 0, 324, 768)));
    assert_eq!(before, two.look_through(false));
    is_at_rest(&mut two.world);
}

#[test]
fn a_look_fades_in_and_out_in_120_ms() {
    for motion in [true, false] {
        let mut two = Two::new();
        two.world.motion(motion);
        two.world.settle();
        let output = two.world.ask(&two.desktopd.program, |client| client.outputs()[0].clone());
        for on in [true, false] {
            two.desktopd.windows.look_through(&output, on).unwrap();
            two.world.ask(&two.desktopd.program, |client| client.caught_up().unwrap());
            let (shots, took) = frames(&mut two.world);
            assert!(is_about(took, 120) && shots.len() > 3, "{motion} {on} {took}");
        }
    }
}

#[test]
fn a_look_is_over_with_the_window_that_is_peeked_at_and_with_desktopd() {
    let mut two = Two::new();
    two.peek(0, true);
    let Two { mut world, programs: [one, _two], desktopd, .. } = two;
    one.ends(&mut world);
    is_at_rest(&mut world);
    assert_eq!(Shot::of(&mut world, 0).at(BOTH.0, BOTH.1), own(TWO, BOTH, 8));
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    desktopd.windows.look_through(&output, true).unwrap();
    desktopd.catches_up(&mut world);
    assert!(near(Shot::of(&mut world, 0).at(SECOND.0, SECOND.1), fill()));
    drop(desktopd);
    is_at_rest(&mut world);
    assert_eq!(Shot::of(&mut world, 0).at(SECOND.0, SECOND.1), own(TWO, SECOND, 8));
}

#[test]
fn what_a_screen_that_goes_had_of_the_windows_is_over_and_it_comes_back_without_it() {
    for slides in [false, true] {
        let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
        to_second(&mut world);
        let _program = window(&mut world);
        let desktopd = Desktopd::on(&mut world);
        press(&mut world, &SUPER_CTRL, KEY_D);
        press(&mut world, &SUPER_CTRL, KEY_LEFT);
        world.settle();
        let before = Shot::of(&mut world, 1);
        let name = world.desktop.shell().windows.screens()[1].0.clone();
        if slides {
            world.motion(true);
            world.desktop.shell().follow_desks(&name, -0.4);
            world.settle();
        } else {
            let outputs = world.ask(&desktopd.program, |client| client.outputs());
            desktopd.windows.look_through(&outputs[1], true).unwrap();
            desktopd.catches_up(&mut world);
        }
        assert_ne!(before, Shot::of(&mut world, 1), "{slides}");
        world.kernel.borrow_mut().found(1, None);
        world.settle();
        assert!(world.desktop.shell().windows.at_rest(), "{slides}");
        is_at_rest(&mut world);
        world.kernel.borrow_mut().found(1, Some((800, 600)));
        world.settle();
        is_at_rest(&mut world);
        assert_eq!(before, Shot::of(&mut world, 1), "{slides}");
    }
}

/// A window where the pointer is.
fn window(world: &mut World) -> Program {
    let program = world.program();
    world.show(&program, SIZE, 7);
    program
}
