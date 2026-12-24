// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desk that is cleared: each window goes past the nearest edge of its
//! screen and leaves some of itself there, and all of them come back.

use input::abi::{KEY_A, KEY_D, KEY_LEFT, KEY_LEFTMETA};
use window_frame::Rect;
use window_protocols::shell::{Key, Phase};
use window_test::Heard;

use super::desks::{SUPER_CTRL, active};
use super::desktopd::Desktopd;
use super::moving::{SIZE, Shot, frames, is_about, is_at_rest, own_corner, pass, press, window_at};
use super::{World, framed};
use crate::screens::BACKGROUND;

/// Presses Super+D.
fn clear(world: &mut World) {
    press(world, &[KEY_LEFTMETA], KEY_D);
}

/// How much of the frame's own border lies between a side of the frame and
/// the window's own pixels.
fn border() -> i32 {
    framed(SIZE).0.surface.x
}

#[test]
fn a_cleared_window_leaves_12_points_of_itself_at_the_nearest_edge_of_its_screen() {
    let (layout, _) = framed(SIZE);
    let (wide, high) = (layout.frame.w, layout.frame.h);
    // Where the frame's corner is, where it goes, and where the window's own
    // pixels are to be seen there.
    let rows = (320, SIZE.1 as i32 - 40);
    let cases = [
        ((40, 300), (12 - wide, 300), Rect::new(0, rows.0 + 20, 12 - border(), rows.1)),
        ((640, 300), (1012, 300), Rect::new(1012 + border(), rows.0 + 20, 12 - border(), rows.1)),
        ((352, 60), (352, 12 - high), Rect::new(372, 0, 280, 12 - border())),
    ];
    for (corner, goes, seen) in cases {
        let mut world = World::one_screen();
        let _program = window_at(&mut world, corner, 7);
        let own = own_corner(corner);
        let all = Rect::new(own.0, own.1, SIZE.0 as i32, SIZE.1 as i32);
        assert!(Shot::of(&mut world, 0).has_window(own, all, 7), "{corner:?}");
        clear(&mut world);
        world.settle();
        let shot = Shot::of(&mut world, 0);
        assert!(shot.has_window(own_corner(goes), seen, 7), "{corner:?}");
        // Nothing of it is left where it was.
        assert!(shot.is_bare(Rect::new(60, 60, 900, 640)), "{corner:?}");
        is_at_rest(&mut world);
    }
}

#[test]
fn a_press_on_one_edge_brings_back_all_windows_over_one_another_as_they_were() {
    let mut world = World::one_screen();
    let _left = window_at(&mut world, (40, 300), 7);
    let front = window_at(&mut world, (200, 350), 8);
    let _right = window_at(&mut world, (640, 200), 9);
    let before = Shot::of(&mut world, 0);
    clear(&mut world);
    world.settle();
    assert!(!active(&mut world, &front));
    // The desktop beside the edges is no edge.
    world.click(30, 420);
    world.settle();
    assert!(world.desktop.titles_shown().is_empty());
    world.click(4, 420);
    world.point(1000, 700);
    world.settle();
    assert_eq!(world.desktop.titles_shown().len(), 3);
    assert_eq!(before, Shot::of(&mut world, 0), "the desk is not as it was");
    is_at_rest(&mut world);
}

#[test]
fn a_desk_that_comes_back_gives_the_keyboard_to_no_window_of_a_desktop_that_does_not_show() {
    let mut world = World::one_screen();
    let program = window_at(&mut world, (40, 300), 7);
    let before = Shot::of(&mut world, 0);
    clear(&mut world);
    press(&mut world, &SUPER_CTRL, KEY_D);
    world.settle();
    clear(&mut world);
    world.settle();
    assert!(world.desktop.titles_shown().is_empty());
    assert!(!active(&mut world, &program));
    world.tap(KEY_A);
    // On its own desktop it is there, and has the keyboard.
    press(&mut world, &SUPER_CTRL, KEY_LEFT);
    world.settle();
    assert_eq!(before, Shot::of(&mut world, 0));
    assert!(active(&mut world, &program));
    let told = world.told(&program);
    let typed =
        |heard: &Heard| matches!(heard, Heard::Key { code, .. } if *code == u32::from(KEY_A));
    assert!(!told.iter().any(typed), "{told:?}");
}

#[test]
fn a_window_takes_200_ms_to_its_edge_and_back_and_is_there_as_on_a_still_desktop() {
    let shots = |motion: bool| {
        let mut world = World::one_screen();
        let _program = window_at(&mut world, (40, 300), 7);
        world.motion(motion);
        let before = Shot::of(&mut world, 0);
        clear(&mut world);
        let (out, took_out) = frames(&mut world);
        world.click(4, 420);
        world.point(1000, 700);
        let (back, took_back) = frames(&mut world);
        is_at_rest(&mut world);
        assert_eq!(back.last(), Some(&before), "the window is not where it was");
        (out, took_out, took_back)
    };
    let (moved, took_out, took_back) = shots(true);
    for took in [took_out, took_back] {
        assert!(is_about(took, 200), "{took}");
    }
    // Each frame shows it a little further to the left.
    let ends: Vec<i32> = moved.iter().filter_map(|shot| Some(shot.reaches(420)?.1)).collect();
    assert!(ends.len() > 6 && ends.is_sorted_by(|one, other| one >= other), "{ends:?}");
    let (still, took, _) = shots(false);
    assert!(is_about(took, 100), "{took}");
    assert_eq!(moved.last(), still.last(), "the edge is not the same");
}

#[test]
fn a_window_turns_round_on_its_way_to_the_edge() {
    let mut world = World::one_screen();
    let _program = window_at(&mut world, (40, 300), 7);
    world.motion(true);
    clear(&mut world);
    pass(&mut world, 50);
    let left = Shot::of(&mut world, 0).reaches(420).unwrap().1;
    clear(&mut world);
    let (back, took) = frames(&mut world);
    assert!(took < 190, "{took}");
    let ends: Vec<i32> = back.iter().map(|shot| shot.reaches(420).unwrap().1).collect();
    // The first frame may be one more of the way out.
    assert!(ends[1] >= left - 60 && ends[1..].is_sorted(), "{left} {ends:?}");
}

#[test]
fn the_edges_stay_as_a_window_opens_and_are_joined_by_it_as_the_desk_is_cleared_again() {
    let mut world = World::one_screen();
    let _left = window_at(&mut world, (40, 300), 7);
    clear(&mut world);
    world.settle();
    let edge = Shot::of(&mut world, 0).at(4, 420);
    assert_ne!(edge, BACKGROUND);
    let _right = window_at(&mut world, (640, 300), 8);
    let shot = Shot::of(&mut world, 0);
    assert_eq!(shot.at(4, 420), edge);
    assert_eq!(world.desktop.titles_shown().len(), 1);
    clear(&mut world);
    world.settle();
    let shot = Shot::of(&mut world, 0);
    assert_eq!(shot.at(4, 420), edge);
    assert_ne!(shot.at(1019, 420), BACKGROUND);
    assert!(shot.is_bare(Rect::new(60, 60, 900, 640)));
    clear(&mut world);
    assert_eq!(world.desktop.titles_shown().len(), 2);
}

#[test]
fn a_window_of_another_screen_goes_to_that_screen_s_edge_and_is_not_seen_on_this_one() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    super::screens::to_second(&mut world);
    let program = world.program();
    world.show(&program, SIZE, 7);
    press(&mut world, &[KEY_LEFTMETA], KEY_LEFT);
    world.follow(&program, SIZE, 7);
    world.settle();
    clear(&mut world);
    world.settle();
    assert!(Shot::of(&mut world, 0).is_bare(Rect::new(0, 0, 1024, 768)));
    let second = Shot::of(&mut world, 1);
    assert_ne!(second.at(4, 300), BACKGROUND);
    assert!(second.is_bare(Rect::new(60, 0, 700, 600)));
}

#[test]
fn desktopd_is_told_that_the_desk_was_cleared_and_not_that_it_came_back() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let _program = window_at(&mut world, (40, 300), 7);
    let told = |world: &mut World| -> Vec<(Key, Phase)> {
        world.settle();
        desktopd.pressed(world).iter().map(|pressed| (pressed.key, pressed.phase)).collect()
    };
    clear(&mut world);
    assert_eq!(told(&mut world), [(Key::Desk, Phase::Pressed)]);
    clear(&mut world);
    assert_eq!(told(&mut world), []);
    // Its own request clears the desk in the same way.
    let serial = desktopd.serial(&mut world);
    desktopd.windows.clear(serial).unwrap();
    assert_eq!(told(&mut world), [(Key::Desk, Phase::Pressed)]);
}

#[test]
fn a_menu_of_a_window_is_done_as_the_desk_is_cleared() {
    let mut world = World::one_screen();
    let program = window_at(&mut world, (40, 300), 7);
    world.ask(&program, |client| client.popup((100, 80), (20, 20), 9, false).unwrap());
    world.settle();
    clear(&mut world);
    world.heard(&program, |heard| *heard == Heard::PopupDone);
}
