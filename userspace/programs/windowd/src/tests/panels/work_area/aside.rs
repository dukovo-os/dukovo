// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A taskbar that comes where the title bar of a window is that fills
//! nothing: the window goes into what is left by the least way, and back when
//! there is room again, unless the person put it elsewhere since.

use input::abi::KEY_DOWN;
use smithay::utils::{Logical, Rectangle};
use window_frame::Theme;

use super::*;

/// A taskbar of 60 columns at the left and at the right of the screen.
const AT_LEFT: Lies =
    Lies { size: (60, 0), edges: LEFT | TOP | BOTTOM, margin: [0; 4], reserve: 60 };
const AT_RIGHT: Lies = Lies { edges: RIGHT | TOP | BOTTOM, ..AT_LEFT };

/// How large the frame of a window of [`SIZE`] is.
fn frame_size() -> (i32, i32) {
    let frame = framed(SIZE).0.frame;
    (frame.w, frame.h)
}

/// Where the frame of the window that opened first is, or of the one at
/// `at` of those that opened.
fn frame(world: &mut World, at: usize) -> Rectangle<i32, Logical> {
    world.desktop.shell().windows.opened()[at].frame()
}

/// The corner of the frame of the window that opened first.
fn at(world: &mut World) -> (i32, i32) {
    let frame = frame(world, 0);
    (frame.loc.x, frame.loc.y)
}

/// Has the frame of the window at `at` of those that opened have its corner
/// at `corner`, as when the person drags it.
fn is_dragged(world: &mut World, at: usize, corner: (i32, i32)) {
    let shell = world.desktop.shell_mut();
    let window = shell.windows.opened()[at].window.clone();
    shell.windows.move_to(&window, corner.into());
    shell.changed.windows = true;
    world.settle();
}

/// A screen with a window of [`SIZE`] whose frame's corner is at `corner`,
/// and a desktopd that shows no taskbar yet.
fn with_window(corner: (i32, i32)) -> (World, Program, Desk) {
    let mut world = World::one_screen();
    let window = world.program();
    world.show(&window, SIZE, 5);
    is_dragged(&mut world, 0, corner);
    let desk = Desk::on(&mut world);
    (world, window, desk)
}

/// Has desktopd take the panel `bar` away.
fn goes(desk: &Desk, world: &mut World, bar: usize) {
    desk.does(world, move |client| client.end_panel(bar));
}

#[test]
fn a_window_goes_out_of_the_way_of_a_taskbar_at_any_edge_and_back_as_it_goes() {
    let (width, height) = frame_size();
    let bar = Theme::basic().bar;
    let low = 768 - bar - 4;
    let cases = [
        (AT_TOP, (300, 10), (300, 48)),
        (TASKBAR, (300, low), (300, 720 - height)),
        // One whose title bar hung over the edge has it whole again.
        (TASKBAR, (300, low + 10), (300, 720 - bar)),
        (AT_LEFT, (10, 300), (60, 300)),
        (AT_RIGHT, (1024 - width, 300), (964 - width, 300)),
        // What does not lie over its title bar moves nothing.
        (AT_TOP, (300, 48), (300, 48)),
        (TASKBAR, (300, 768 - height), (300, 768 - height)),
        (AT_LEFT, (60, 10), (60, 10)),
    ];
    for (lies, from, to) in cases {
        let (mut world, window, desk) = with_window(from);
        let asked = |world: &mut World| {
            world.ask(&window, |client| {
                client.caught_up().unwrap();
                client.asked()
            })
        };
        let before = asked(&mut world);
        let bar = desk.shows(&mut world, Layer::Panel, lies, Ink::Pattern(2));
        assert_eq!(at(&mut world), to, "{lies:?}");
        assert_eq!(asked(&mut world), before, "{lies:?}: it was asked for another size");
        goes(&desk, &mut world, bar);
        assert_eq!(at(&mut world), from, "{lies:?}");
    }
}

#[test]
fn a_taskbar_that_grows_or_goes_to_another_edge_has_each_window_reckoned_from_where_it_was() {
    let (mut world, _window, desk) = with_window((10, 10));
    let bar = desk.shows(&mut world, Layer::Panel, AT_TOP, Ink::Pattern(2));
    assert_eq!(at(&mut world), (10, 48));
    becomes(&desk, &mut world, bar, Lies { size: (0, 100), reserve: 100, ..AT_TOP });
    assert_eq!(at(&mut world), (10, 100));
    becomes(&desk, &mut world, bar, AT_TOP);
    assert_eq!(at(&mut world), (10, 48));
    becomes(&desk, &mut world, bar, AT_LEFT);
    assert_eq!(at(&mut world), (60, 10));
    becomes(&desk, &mut world, bar, TASKBAR);
    assert_eq!(at(&mut world), (10, 10));
}

#[test]
fn a_window_that_the_person_put_elsewhere_since_stays_there() {
    let (mut world, _window, desk) = with_window((300, 10));
    let bar = desk.shows(&mut world, Layer::Panel, AT_TOP, Ink::Pattern(2));
    assert_eq!(at(&mut world), (300, 48));
    drags(&mut world, (400, 60), (450, 160));
    let put = at(&mut world);
    assert_eq!(put, (350, 148));
    goes(&desk, &mut world, bar);
    assert_eq!(at(&mut world), put);
    // One that is dragged back to where the taskbar had put it is there by
    // the person's hand too.
    let bar = desk.shows(&mut world, Layer::Panel, AT_TOP, Ink::Pattern(2));
    is_dragged(&mut world, 0, (300, 48));
    goes(&desk, &mut world, bar);
    assert_eq!(at(&mut world), (300, 48));
}

#[test]
fn a_window_that_hangs_over_an_edge_of_the_screen_does_so_still() {
    // Its buttons are at the right, and to be seen; its beginning is not.
    let (mut world, _window, desk) = with_window((-100, 300));
    let bar = desk.shows(&mut world, Layer::Panel, AT_TOP, Ink::Pattern(2));
    assert_eq!(at(&mut world), (-100, 300));
    becomes(&desk, &mut world, bar, AT_LEFT);
    assert_eq!(at(&mut world), (-100, 300));
    goes(&desk, &mut world, bar);
    assert_eq!(at(&mut world), (-100, 300));
}

#[test]
fn a_window_larger_than_what_is_left_is_asked_to_be_as_large_as_that_and_has_its_size_again() {
    let mut world = World::one_screen();
    let window = world.program();
    let large = (1000, 600);
    world.show(&window, large, 5);
    is_dragged(&mut world, 0, (5, 40));
    let before = frame(&mut world, 0);
    assert!(before.size.w > 964);
    let desk = Desk::on(&mut world);
    world.told(&window);
    let bar = desk.shows(&mut world, Layer::Panel, AT_LEFT, Ink::Pattern(2));
    let ((width, height), maximized) = world.follow(&window, large, 6);
    world.settle();
    assert_eq!((height, maximized), (600, false));
    let smaller = frame(&mut world, 0);
    assert_eq!((smaller.loc.x, smaller.size.w), (60, 964), "{width}");
    assert_eq!((smaller.loc.y, smaller.size.h), (before.loc.y, before.size.h));
    goes(&desk, &mut world, bar);
    assert_eq!(world.follow(&window, large, 7), (large, false));
    world.settle();
    assert_eq!(frame(&mut world, 0), before);
}

#[test]
fn a_maximized_window_is_in_reach_of_the_person_once_it_is_restored() {
    let (mut world, window, desk) = with_window((300, 10));
    arrow(&mut world, &window, KEY_UP, 6);
    let bar = desk.shows(&mut world, Layer::Panel, AT_TOP, Ink::Pattern(2));
    world.follow(&window, SIZE, 7);
    assert_eq!(arrow(&mut world, &window, KEY_DOWN, 8), SIZE);
    assert_eq!(at(&mut world), (300, 48));
    // Restored without the taskbar it is where it was.
    arrow(&mut world, &window, KEY_UP, 6);
    goes(&desk, &mut world, bar);
    world.follow(&window, SIZE, 7);
    assert_eq!(arrow(&mut world, &window, KEY_DOWN, 8), SIZE);
    assert_eq!(at(&mut world), (300, 10));
}

#[test]
fn a_taskbar_that_hides_itself_and_a_window_over_all_of_the_screen_move_nothing() {
    let (mut world, window, desk) = with_window((300, 10));
    let hides = Lies { reserve: 0, ..AT_TOP };
    let bar = desk.shows(&mut world, Layer::Panel, hides, Ink::Pattern(2));
    assert_eq!(at(&mut world), (300, 10));
    assert_eq!(asks(&mut world, &window, true, None), (1024, 768));
    world.show(&window, (1024, 768), 7);
    becomes(&desk, &mut world, bar, AT_TOP);
    let whole = frame(&mut world, 0);
    assert_eq!((whole.loc.x, whole.loc.y, whole.size.w, whole.size.h), (0, 0, 1024, 768));
    asks(&mut world, &window, false, None);
    world.show(&window, SIZE, 8);
    world.settle();
    assert_eq!(at(&mut world), (300, 48));
}

#[test]
fn only_the_windows_of_the_taskbar_s_own_screen_move() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let programs = [world.program(), world.program()];
    for (place, program) in programs.iter().enumerate() {
        world.show(program, SIZE, 5);
        is_dragged(&mut world, place, (1024 * place as i32 + 300, 10));
    }
    let desk = Desk::on(&mut world);
    desk.does(&mut world, |client| client.show_panel(1, Layer::Panel, AT_TOP, Ink::Pattern(2)));
    let [first, second] = [0, 1].map(|at| frame(&mut world, at).loc);
    assert_eq!([(first.x, first.y), (second.x, second.y)], [(300, 10), (1324, 48)]);
}

#[test]
fn a_screen_that_changes_while_a_window_is_aside_leaves_it_in_reach() {
    let (mut world, _window, desk) = with_window((600, 10));
    let bar = desk.shows(&mut world, Layer::Panel, AT_TOP, Ink::Pattern(2));
    assert_eq!(at(&mut world), (600, 48));
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 1.5}}}"#);
    let there = at(&mut world);
    goes(&desk, &mut world, bar);
    assert_eq!(at(&mut world), there, "it went to a place of the screen as it was");
    assert!(there.0 + 40 < 683 && there.1 < 500, "{there:?}");
}
