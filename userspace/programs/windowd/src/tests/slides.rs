// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A screen's desktops as they slide past: which way, how far apart and how
//! long, by the keys and by fingers.

use display_pattern::pattern;
use input::abi::{KEY_D, KEY_LEFT, KEY_RIGHT};
use window_frame::Rect;
use window_protocols::shell::{EVERY_DESKTOP, SceneKind};
use window_test::panels::Paper;

use super::desks::SUPER_CTRL;
use super::desktopd::{Desktopd, started};
use super::direct::fills;
use super::moving::{SIZE, Shot, frames, is_about, is_at_rest, own_corner, pass, press, window_at};
use super::{Program, World};
use crate::screens::BACKGROUND;

/// Where the windows' frames have their corners.
const AT: (i32, i32) = (352, 268);

/// The row of the screen that goes through the middle of the windows.
const ROW: i32 = AT.1 + 120;

/// A window on each of two desktops, with the patterns 7 and 8 and at the
/// same place, and the first of them showing.
fn two_desks(world: &mut World) -> [Program; 2] {
    let first = window_at(world, AT, 7);
    press(world, &SUPER_CTRL, KEY_D);
    world.settle();
    let second = window_at(world, AT, 8);
    press(world, &SUPER_CTRL, KEY_LEFT);
    world.settle();
    [first, second]
}

/// Whether `shot` shows the window of `seed` `by` pixels to the right of its
/// place, as much of it as the screen has.
fn has_moved(shot: &Shot, by: i32, seed: u32) -> bool {
    let own = own_corner((AT.0 + by, AT.1));
    let (first, last) = (own.0.max(0), (own.0 + SIZE.0 as i32).min(1024));
    // The frame's corners are round: the last rows are not looked at.
    let there = Rect::new(first, own.1, last - first, SIZE.1 as i32 - 20);
    there.w > 0 && shot.has_window(own, there, seed)
}

/// The name of the first screen.
fn screen(world: &mut World) -> String {
    world.desktop.shell().windows.screens()[0].0.clone()
}

/// Fingers have the desktops of the first screen off their place by `share`.
fn follow(world: &mut World, share: f64) -> Shot {
    let screen = screen(world);
    world.desktop.shell().follow_desks(&screen, share);
    world.settle();
    Shot::of(world, 0)
}

#[test]
fn the_desktop_after_comes_in_from_the_right_48_points_behind_the_one_that_goes() {
    let mut world = World::one_screen();
    let _programs = two_desks(&mut world);
    world.motion(true);
    let before = Shot::of(&mut world, 0);
    assert_eq!(before, follow(&mut world, 0.0), "a desktop that is not moved is not as it was");
    // A screen and the gap are 1072 points wide.
    for share in [0.25, 0.5, 0.75] {
        let shot = follow(&mut world, share);
        let gone = (1072.0 * share) as i32;
        if gone < AT.0 + SIZE.0 as i32 {
            assert!(has_moved(&shot, -gone, 7), "{share}");
        }
        if 1072 - gone + AT.0 < 1000 {
            assert!(has_moved(&shot, 1072 - gone, 8), "{share}");
        }
    }
}

#[test]
fn the_desktop_before_comes_in_from_the_left() {
    let mut world = World::one_screen();
    let _programs = two_desks(&mut world);
    press(&mut world, &SUPER_CTRL, KEY_RIGHT);
    world.settle();
    world.motion(true);
    let shot = follow(&mut world, -0.5);
    assert!(has_moved(&shot, 536, 8) && has_moved(&shot, -536, 7));
}

#[test]
fn at_an_end_of_the_row_the_desktop_gives_a_little_and_comes_back() {
    let mut world = World::one_screen();
    let _programs = two_desks(&mut world);
    world.motion(true);
    let before = Shot::of(&mut world, 0);
    // 6 of 100 of a screen and the gap at the most.
    let shot = follow(&mut world, -1.0);
    assert!(has_moved(&shot, 64, 7));
    let screen = screen(&mut world);
    world.desktop.shell().let_go_of_desks(&screen, true);
    let (shots, _) = frames(&mut world);
    assert_eq!(shots.last(), Some(&before));
    is_at_rest(&mut world);
}

#[test]
fn a_desktop_takes_200_ms_to_come_and_shows_as_on_a_still_desktop() {
    let mut world = World::one_screen();
    let _programs = two_desks(&mut world);
    let first = Shot::of(&mut world, 0);
    press(&mut world, &SUPER_CTRL, KEY_RIGHT);
    world.settle();
    let second = Shot::of(&mut world, 0);
    press(&mut world, &SUPER_CTRL, KEY_LEFT);
    world.motion(true);
    world.settle();
    press(&mut world, &SUPER_CTRL, KEY_RIGHT);
    let (shots, took) = frames(&mut world);
    assert!(is_about(took, 200), "{took}");
    assert_eq!(shots.last(), Some(&second), "the second desktop is not as it was");
    // The one that goes is seen a little further to the left each time.
    let goes: Vec<i32> = shots.iter().filter_map(|shot| Some(shot.reaches(ROW)?.0)).collect();
    let out = goes.iter().position(|left| *left == 0).unwrap_or(goes.len());
    assert!(goes[..out].is_sorted_by(|one, other| one >= other), "{goes:?}");
    is_at_rest(&mut world);
    press(&mut world, &SUPER_CTRL, KEY_LEFT);
    let (shots, _) = frames(&mut world);
    assert_eq!(shots.last(), Some(&first), "the first desktop is not as it was");
    is_at_rest(&mut world);
}

#[test]
fn a_motion_that_shows_nothing_yet_has_a_frame_for_each_beat_and_no_more() {
    let mut world = World::one_screen();
    let _program = window_at(&mut world, AT, 7);
    press(&mut world, &SUPER_CTRL, KEY_D);
    world.settle();
    world.motion(true);
    world.settle();
    // From an empty desktop: the window is off the screen at first.
    press(&mut world, &SUPER_CTRL, KEY_LEFT);
    let (until, mut drawn) = (world.now() + 200_000_000, 0);
    while world.now() < until {
        let now = world.now();
        drawn += usize::from(world.desktop.due(now).is_some_and(|due| due <= now));
        world.turn();
    }
    assert!((8..=14).contains(&drawn), "{drawn}");
}

#[test]
fn a_change_in_the_middle_of_another_starts_from_where_the_desktops_are() {
    let mut world = World::one_screen();
    let _programs = two_desks(&mut world);
    world.motion(true);
    let first = Shot::of(&mut world, 0);
    press(&mut world, &SUPER_CTRL, KEY_RIGHT);
    pass(&mut world, 40);
    let gone = Shot::of(&mut world, 0).reaches(ROW).unwrap().0;
    assert!(gone < AT.0);
    press(&mut world, &SUPER_CTRL, KEY_LEFT);
    let (shots, took) = frames(&mut world);
    assert!(took < 190, "{took}");
    assert_eq!(shots.last(), Some(&first), "the first desktop is not as it was");
}

#[test]
fn fingers_that_catch_the_desktops_as_they_slide_move_them_on_from_where_they_are() {
    let mut world = World::one_screen();
    let _programs = two_desks(&mut world);
    world.motion(true);
    let on_screen = |shot: &Shot| (-1072..=1072).find(|by| has_moved(shot, *by, 8));
    let second = |shot: &Shot| on_screen(shot).unwrap();
    // It is caught by where it is and not by the time: when the first frame
    // of the slide comes hangs on how soon the programs answered. One that
    // comes so late that little of the way is left goes back for another try.
    let slides = |world: &mut World| {
        press(world, &SUPER_CTRL, KEY_RIGHT);
        let slid_by = world.now() + 200_000_000;
        let mut at = None;
        while at.is_none_or(|by| by > 500) && world.now() < slid_by {
            world.turn();
            at = on_screen(&Shot::of(world, 0));
        }
        let caught = at.filter(|by| (201..=500).contains(by));
        if caught.is_none() {
            press(world, &SUPER_CTRL, KEY_LEFT);
            frames(world);
        }
        caught
    };
    let before = (0..10).find_map(|_| slides(&mut world)).expect("no slide was caught");
    // A frame or two later they have hold of it.
    let caught = second(&follow(&mut world, 0.0));
    assert!((before - 200..=before).contains(&caught), "from {before} to {caught}");
    pass(&mut world, 100);
    assert_eq!(second(&Shot::of(&mut world, 0)), caught);
    // Back to the first desktop, and on past the second, which is the last.
    let back = second(&follow(&mut world, -0.1));
    assert!((caught + 1..=caught + 107).contains(&back), "from {caught} to {back}");
    let on = second(&follow(&mut world, 0.1));
    assert!((caught - 107..caught).contains(&on), "from {caught} to {on}");
    let screen = screen(&mut world);
    world.desktop.shell().let_go_of_desks(&screen, false);
    let (shots, _) = frames(&mut world);
    assert_eq!(second(shots.last().unwrap()), 0);
    is_at_rest(&mut world);
}

#[test]
fn a_window_that_fills_the_screen_fades_with_its_desktop_and_shows_nothing_under_it() {
    let mut world = World::one_screen();
    let _under = window_at(&mut world, AT, 7);
    let program = world.program();
    fills(&mut world, &program, 8);
    world.ask(&program, |client| client.repaint(200)).unwrap();
    press(&mut world, &SUPER_CTRL, KEY_D);
    press(&mut world, &SUPER_CTRL, KEY_LEFT);
    is_at_rest(&mut world);
    for (key, ends) in [(KEY_RIGHT, BACKGROUND), (KEY_LEFT, [200; 3])] {
        press(&mut world, &SUPER_CTRL, key);
        let (shots, took) = frames(&mut world);
        assert!(is_about(took, 100), "{took}");
        // One color, which is less of the one desktop's with each frame.
        let shades: Vec<[u8; 3]> = shots.iter().map(|shot| shot.at(AT.0 + 50, AT.1 + 50)).collect();
        for (shot, shade) in shots.iter().zip(&shades) {
            assert_eq!(shot.count(*shade), 1024 * 768, "{shades:?}");
        }
        assert_eq!(shades.last(), Some(&ends));
        let between = |shade: &[u8; 3]| BACKGROUND[0] < shade[0] && shade[0] < 200;
        assert!(shades.iter().filter(|shade| between(shade)).count() > 2, "{shades:?}");
        is_at_rest(&mut world);
    }
}

#[test]
fn a_window_on_all_desktops_stays_where_it_is_as_they_slide() {
    let mut world = World::one_screen();
    let _programs = two_desks(&mut world);
    let _stays = window_at(&mut world, (352, 40), 9);
    let desktopd = Desktopd::on(&mut world);
    let list = desktopd.list(&mut world);
    let front = list.windows.iter().find(|window| window.active()).unwrap();
    desktopd.windows.show_everywhere(front.id, true).unwrap();
    desktopd.catches_up(&mut world);
    world.motion(true);
    let shot = follow(&mut world, 0.5);
    let own = own_corner((352, 40));
    let there = Rect::new(own.0, own.1, SIZE.0 as i32, SIZE.1 as i32 - 20);
    assert!(shot.has_window(own, there, 9));
    assert!(has_moved(&shot, 536, 8));
}

#[test]
fn the_picture_behind_the_windows_stays_and_fades_into_that_of_the_desktop_that_comes() {
    let mut world = World::one_screen();
    let _programs = two_desks(&mut world);
    let desktopd = started(&mut world);
    let gives = |world: &mut World, desktop: u32, seed: u32| {
        let paper = Paper::of((1024, 768), seed);
        world.ask(&desktopd, move |client| client.paper(0, desktop, paper).unwrap());
        world.settle();
    };
    gives(&mut world, EVERY_DESKTOP, 1);
    world.motion(true);
    let at = (200, 700);
    let [one, two] = [1, 2].map(|seed| pattern::colour(seed, at.0 as u32, at.1 as u32));
    // Both desktops have the same picture: it is there all the while.
    for share in [0.0, 0.3, 0.6] {
        assert_eq!(follow(&mut world, share).at(at.0, at.1), one, "{share}");
    }
    gives(&mut world, 1, 2);
    let shot = follow(&mut world, 0.5);
    for (part, (one, two)) in shot.at(at.0, at.1).into_iter().zip(one.into_iter().zip(two)) {
        assert!(part.abs_diff(u8::midpoint(one, two)) <= 2, "{part} of {one} and {two}");
    }
}

#[test]
fn where_nothing_moves_one_desktop_fades_into_the_other_in_100_ms() {
    let mut world = World::one_screen();
    let _programs = two_desks(&mut world);
    press(&mut world, &SUPER_CTRL, KEY_RIGHT);
    let (shots, took) = frames(&mut world);
    assert!(is_about(took, 100), "{took}");
    for shot in &shots {
        // Nothing of either window is anywhere else than in its place.
        assert!(
            shot.is_bare(Rect::new(0, 0, 250, 768)) && shot.is_bare(Rect::new(780, 0, 244, 768))
        );
    }
    assert!(!has_moved(&shots[0], 0, 7) && !has_moved(&shots[0], 0, 8));
    assert!(has_moved(shots.last().unwrap(), 0, 8));
    is_at_rest(&mut world);
}

#[test]
fn fingers_that_let_go_finish_the_change_or_take_it_back() {
    for on in [true, false] {
        let mut world = World::one_screen();
        let _programs = two_desks(&mut world);
        world.motion(true);
        follow(&mut world, 0.5);
        let screen = screen(&mut world);
        world.desktop.shell().let_go_of_desks(&screen, on);
        let (shots, took) = frames(&mut world);
        // Half of the way is half of the time.
        assert!(is_about(took, 100), "{on} {took}");
        assert!(has_moved(shots.last().unwrap(), 0, if on { 8 } else { 7 }), "{on}");
        let shown = world.desktop.shell().windows.desks().row(&screen).shown();
        assert_eq!(shown, usize::from(on));
        is_at_rest(&mut world);
    }
}

#[test]
fn a_desktop_comes_at_once_while_the_desktop_has_a_view_of_the_screen() {
    let mut world = World::one_screen();
    let _programs = two_desks(&mut world);
    world.motion(true);
    let desktopd = Desktopd::on(&mut world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    let scene = desktopd.shell.scene(&output, SceneKind::Spread).unwrap();
    scene.commit(0).unwrap();
    desktopd.catches_up(&mut world);
    press(&mut world, &SUPER_CTRL, KEY_RIGHT);
    let screen = screen(&mut world);
    assert!(!world.desktop.shell().windows.views.slides.lives(&screen));
    drop(scene);
    desktopd.catches_up(&mut world);
    assert!(has_moved(&Shot::of(&mut world, 0), 0, 8));
}
