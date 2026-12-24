// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A session put back: what a window server that is started again in
//! its desktop finds as the one before it left it (ADR 0848).

use display_pattern::pattern;
use input::abi::{
    BTN_LEFT, KEY_D, KEY_DOWN, KEY_LEFT, KEY_LEFTALT, KEY_LEFTMETA, KEY_RIGHT, KEY_TAB,
};

use super::desks::{SUPER_CTRL, active, chord};
use super::kept::{closes, drags, file, opens, opens_unseen, world_on, world_under};
use super::snap::{arrow, draws_on, fills};
use super::{World, framed};
use crate::places::AWAITED_NS;
use crate::screens::BACKGROUND;

/// The size of the windows' own pixels as their programs choose it.
const SIZE: (u32, u32) = (320, 200);

/// How far down and to the right of the window before it a window
/// first shows.
const STEP: i32 = 32;

const SCREENS: [Option<(u32, u32)>; 1] = [Some((1024, 768))];

/// Where the own pixels begin of a window of [`SIZE`] whose frame's
/// corner is at `corner`.
fn own(corner: (i32, i32)) -> (u32, u32) {
    let (layout, _) = framed(SIZE);
    ((corner.0 + layout.surface.x) as u32, (corner.1 + layout.surface.y) as u32)
}

/// Ends the window server of `world` as [`crate::session::Session::end`]
/// does: what it knows of the windows is written.
fn ends(mut world: World) {
    world.desktop.write_places();
    assert_eq!(world.desktop.said(), Vec::<String>::new());
}

#[test]
fn the_windows_that_were_open_are_put_back_on_their_desktops_as_they_were() {
    let file = file("put-back");
    let (_, corner) = framed(SIZE);
    let stepped = |steps: i32| (corner.0 + steps * STEP, corner.1 + steps * STEP);
    let moved = {
        let mut world = world_on(&file, &SCREENS);
        let (main, log, other, side) =
            (world.program(), world.program(), world.program(), world.program());
        // On the first desktop: `main`, dragged; `log`, minimized; and
        // `other`, closed.
        opens(&mut world, &main, "main", SIZE, 1);
        let moved = drags(&mut world, corner);
        opens(&mut world, &log, "log", SIZE, 2);
        let log_own = own(stepped(1));
        assert_eq!(world.colour(log_own.0, log_own.1), pattern::colour(2, 0, 0));
        chord(&mut world, &[KEY_LEFTMETA], KEY_DOWN);
        assert_ne!(world.colour(log_own.0, log_own.1), pattern::colour(2, 0, 0));
        opens(&mut world, &other, "other", SIZE, 3);
        closes(&mut world, &other);
        // On a second: `side`, snapped to the left, the sides meeting a
        // hundred to the right of the middle.
        chord(&mut world, &SUPER_CTRL, KEY_D);
        opens(&mut world, &side, "side", SIZE, 4);
        arrow(&mut world, &side, KEY_LEFT, 5);
        world.point(510, 400);
        world.button(BTN_LEFT, true);
        world.point(560, 400);
        world.point(610, 400);
        let size = draws_on(&mut world, &side, 6).unwrap();
        world.button(BTN_LEFT, false);
        assert_eq!(draws_on(&mut world, &side, 6), None);
        fills(&mut world, ((0, 0), (612, 768)), size, 6);
        ends(world);
        moved
    };

    // The window server that is started in its place has the second
    // desktop show, as it did.
    let mut world = world_under(&file, &SCREENS, true);
    let (main, log, other, side) =
        (world.program(), world.program(), world.program(), world.program());
    let (main_own, log_own) = (own(moved), own(stepped(1)));
    // `main` and `log` are on the first again, whatever shows: neither
    // shows here, and neither takes the keyboard.
    assert_eq!(opens_unseen(&mut world, &main, "main", (200, 100), 11), (SIZE, false));
    opens_unseen(&mut world, &log, "log", (200, 100), 12);
    assert_eq!(world.colour(main_own.0, main_own.1), BACKGROUND);
    assert!(!active(&mut world, &main) && !active(&mut world, &log));
    // `side` is asked to fill the left side as far as the sides met,
    // for its first frame, and has the keyboard.
    let (size, _) = opens(&mut world, &side, "side", SIZE, 14);
    fills(&mut world, ((0, 0), (612, 768)), size, 14);
    assert!(active(&mut world, &side));
    // `other` was not open: it shows where the person is.
    assert_eq!(opens(&mut world, &other, "other", (200, 100), 13), (SIZE, false));
    let other_own = own(stepped(2));
    assert_eq!(world.colour(other_own.0, other_own.1), pattern::colour(13, 0, 0));
    assert!(active(&mut world, &other));

    // On the first desktop `main` is where it was dragged to, and `log`
    // is minimized still: the list of windows brings it back.
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    assert_eq!(world.colour(main_own.0, main_own.1), pattern::colour(11, 0, 0));
    assert_ne!(world.colour(log_own.0, log_own.1), pattern::colour(12, 0, 0));
    assert_eq!(world.colour(other_own.0 + 300, other_own.1 + 190), BACKGROUND);
    chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    assert_eq!(world.colour(log_own.0, log_own.1), pattern::colour(12, 0, 0));
    assert!(active(&mut world, &log));
    // A window that was put back and is closed and opened anew shows
    // where the person is, as any that is known again.
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    closes(&mut world, &main);
    assert_eq!(opens(&mut world, &main, "main", (200, 100), 15), (SIZE, false));
    assert_eq!(world.colour(main_own.0, main_own.1), pattern::colour(15, 0, 0));
    closes(&mut world, &main);
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    opens(&mut world, &main, "main", (200, 100), 16);
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    ends(world);

    // A desktop's first window server puts nothing back. Where the person
    // keeps no desktops either, there is the one, `main` shows on it though
    // it was open on another than showed, and the sides meet in the middle.
    let mut world = World::new(&SCREENS, false);
    world.desktop.keep_places(file.clone(), None, false);
    let (main, side) = (world.program(), world.program());
    assert_eq!(opens(&mut world, &main, "main", (200, 100), 21), (SIZE, false));
    assert_eq!(world.colour(main_own.0, main_own.1), pattern::colour(21, 0, 0));
    assert!(active(&mut world, &main));
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    assert_eq!(world.colour(main_own.0, main_own.1), pattern::colour(21, 0, 0));
    closes(&mut world, &main);
    let (size, _) = opens(&mut world, &side, "side", SIZE, 22);
    fills(&mut world, ((0, 0), (512, 768)), size, 22);
    std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
}

#[test]
fn a_window_that_was_open_is_awaited_for_half_a_minute_and_then_shows_where_the_person_is() {
    let file = file("awaited");
    let (_, corner) = framed(SIZE);
    {
        let mut world = world_on(&file, &SCREENS);
        let main = world.program();
        opens(&mut world, &main, "main", SIZE, 1);
        chord(&mut world, &SUPER_CTRL, KEY_D);
        ends(world);
    }
    let mut world = world_under(&file, &SCREENS, true);
    let started = world.now();
    world.settle();
    // Nothing else is due on a still desktop.
    let now = world.now();
    assert_eq!(world.desktop.due(now), Some(started + AWAITED_NS));
    world.kernel.borrow_mut().pass(started + AWAITED_NS - now);
    world.turn();
    // The file is written without the mark, and then nothing is due.
    let now = world.now();
    assert!(world.desktop.due(now).is_some_and(|due| due <= now + 1_000_000_000));
    world.kernel.borrow_mut().pass(1_000_000_000);
    world.settle();
    assert_eq!(world.desktop.due(world.now()), None);
    assert_eq!(world.desktop.said(), Vec::<String>::new());
    // `main` was on the first desktop, and shows on the second, where
    // the person is.
    let main = world.program();
    assert_eq!(opens(&mut world, &main, "main", (200, 100), 2), (SIZE, false));
    let main_own = own(corner);
    assert_eq!(world.colour(main_own.0, main_own.1), pattern::colour(2, 0, 0));
    assert!(active(&mut world, &main));
    std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
}
