// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pointer's pictures: the size and the colour the person set, a
//! shape a program asks for by its name, and a shape that turns (ADR
//! 0877).

use window_test::{Heard, PointerShape};

use super::World;
use super::rig::Showed;
use super::screens::{point_in, set};
use crate::pointer::{Colour, Pointers};
use crate::settings::PointerLooks;

/// The built-in pointers at `size` points, in `colour`, turning or
/// `still`.
fn pointers(size: u32, colour: Colour, still: bool) -> Pointers {
    let looks = PointerLooks { size, colour, ..PointerLooks::default() };
    let (pointers, wrong) = Pointers::as_set(&looks, still, &[]);
    assert_eq!(wrong, Vec::<String>::new());
    pointers
}

/// Whether each thing of `showed` is the pointer's alone: no frame was
/// drawn for it.
fn pointer_alone(showed: &[Showed]) -> bool {
    showed.iter().all(|showed| !showed.main && showed.damage.is_empty())
}

#[test]
fn the_pointer_is_as_large_as_the_person_has_it_and_points_with_the_same_tip() {
    let mut world = World::one_screen();
    world.point(100, 50);
    world.settle();
    // As built the arrow is 32 wide, and its tip 4 across and 2 down.
    let showed = world.showed_since(0);
    assert_eq!(showed.last().unwrap().pointer_at, Some((96, 48)));
    let before = world.showed();
    world.desktop.point_with(pointers(64, Colour::Yellow, false));
    world.settle();
    let showed = world.showed_since(before);
    assert!(showed.iter().any(|showed| showed.pointer), "{showed:?}");
    assert!(pointer_alone(&showed), "{showed:?}");
    // The tip points at the same place: the picture's corner is twice
    // as far from it.
    assert_eq!(showed.last().unwrap().pointer_at, Some((92, 46)));
    // The same pointers again are no other picture.
    let before = world.showed();
    world.desktop.point_with(pointers(64, Colour::Yellow, false));
    world.settle();
    assert_eq!(world.showed(), before);
    // Another colour is.
    world.desktop.point_with(pointers(64, Colour::Black, false));
    world.settle();
    let showed = world.showed_since(before);
    assert!(showed.iter().any(|showed| showed.pointer) && pointer_alone(&showed), "{showed:?}");
}

#[test]
fn on_a_magnified_screen_the_pointer_is_drawn_for_its_pixels_up_to_its_plane_s_size() {
    let mut world = World::one_screen();
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 2}}}"#);
    // The middle of the point (100, 50) is the pixel (201, 101). The
    // arrow of 32 points is 64 pixels there, its tip 8 across and 4
    // down.
    point_in(&mut world, (512, 384), (100, 50));
    world.settle();
    assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((193, 97)));
    // At 64 points it is 128 pixels, all the plane has room for.
    world.desktop.point_with(pointers(64, Colour::White, false));
    world.settle();
    assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((185, 93)));
    // At three pixels to a point the arrow of 32 points is 96 pixels,
    // its tip 12 across and 6 down. That of 64 would be 192, and is
    // the 128 that fit, pointing at the same place with its tip 16
    // across and 8 down.
    world.desktop.point_with(pointers(32, Colour::White, false));
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 3}}}"#);
    point_in(&mut world, (341, 256), (100, 50));
    world.settle();
    let (x, y) = world.showed_since(0).last().unwrap().pointer_at.unwrap();
    world.desktop.point_with(pointers(64, Colour::White, false));
    world.settle();
    assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((x + 12 - 16, y + 6 - 8)));
}

#[test]
fn a_program_that_names_a_shape_is_shown_it_with_no_frame_drawn() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.heard(&program, |heard| matches!(heard, Heard::Enter(..)));
    world.settle();
    // The arrow, over the window in the screen's middle.
    assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((512 - 4, 384 - 2)));
    let before = world.showed();
    world.ask(&program, |client| client.point_as(PointerShape::Text)).unwrap();
    world.settle();
    let showed = world.showed_since(before);
    assert!(showed.iter().any(|showed| showed.pointer), "{showed:?}");
    assert!(pointer_alone(&showed), "{showed:?}");
    // The beam points with its middle.
    assert_eq!(showed.last().unwrap().pointer_at, Some((512 - 16, 384 - 16)));
    // A name windowd has no drawing for is the nearest it has: the
    // arrow for zooming in.
    world.ask(&program, |client| client.point_as(PointerShape::ZoomIn)).unwrap();
    world.settle();
    assert_eq!(world.showed_since(before).last().unwrap().pointer_at, Some((512 - 4, 384 - 2)));
    // Off the window the pointer is windowd's arrow, whatever the
    // program asked for last.
    world.ask(&program, |client| client.point_as(PointerShape::Crosshair)).unwrap();
    world.settle();
    world.point(10, 10);
    world.settle();
    assert_eq!(world.showed_since(before).last().unwrap().pointer_at, Some((6, 8)));
}

#[test]
fn a_busy_pointer_turns_in_its_plane_alone_and_stands_still_where_nothing_moves() {
    let mut world = World::one_screen();
    world.desktop.point_with(pointers(32, Colour::White, false));
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.heard(&program, |heard| matches!(heard, Heard::Enter(..)));
    world.settle();
    world.ask(&program, |client| client.point_as(PointerShape::Wait)).unwrap();
    // The program's answer comes once its request is sent, which the
    // desktop may not have read yet: the next turn reads it.
    world.turn();
    // 1.1 seconds, a turn: 550 turns of the loop of 2 milliseconds.
    let before = world.showed();
    let mut woken = 0;
    for _ in 0..550 {
        woken += usize::from(world.desktop.due(world.now()).is_some());
        world.turn();
    }
    let showed = world.showed_since(before);
    let pictures = showed.iter().filter(|showed| showed.pointer).count();
    // A picture for each of the turn's 24 steps, give or take the one
    // the count began or ended in, and the one for the ring itself.
    assert!((23..=26).contains(&pictures), "{pictures} pictures: {showed:?}");
    assert!(pointer_alone(&showed), "{showed:?}");
    assert!(woken == 550, "the desktop waits for the next step: {woken}");
    assert!(showed.iter().all(|showed| showed.pointer_at == Some((512 - 16, 384 - 16))));
    // Where the person has nothing move by itself, the ring stands.
    world.desktop.point_with(pointers(32, Colour::White, true));
    world.settle();
    let before = world.showed();
    for _ in 0..100 {
        world.turn();
        assert_eq!(world.desktop.due(world.now()), None);
    }
    assert_eq!(world.showed(), before);
    // And a ring that turns stops being drawn when the pointer leaves
    // the program's window.
    world.desktop.point_with(pointers(32, Colour::White, false));
    world.point(10, 10);
    world.settle();
    let before = world.showed();
    for _ in 0..100 {
        world.turn();
        assert_eq!(world.desktop.due(world.now()), None);
    }
    assert_eq!(world.showed(), before);
}

#[test]
fn a_window_that_follows_the_pointer_shows_the_move_shape_until_it_is_let_go() {
    use input::abi::BTN_LEFT;

    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.settle();
    let (layout, corner) = super::framed((320, 200));
    // A press on the title, and a pull far enough for the window to
    // follow: the four arrows, which point with their middle.
    let (x, y) = (corner.0 + layout.frame.w / 2, corner.1 + 10);
    world.point(x, y);
    world.button(BTN_LEFT, true);
    world.settle();
    assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((x - 4, y - 2)));
    world.point(x + 40, y + 30);
    world.settle();
    assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((x + 40 - 16, y + 30 - 16)));
    world.button(BTN_LEFT, false);
    world.settle();
    assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((x + 40 - 4, y + 30 - 2)));
}
