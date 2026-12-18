// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a touchpad's fingers come to on the desktop (ADR 1132):
//! scrolling without notches and its stop, a pinch as Ctrl with the
//! wheel, and the swipes of three fingers through the windows, to the
//! desktop and back. The touchpad's own rules are the `touchpad`
//! library's, tested there.

use input::abi::KEY_LEFTCTRL;
use smithay::backend::input::AxisSource;
use touchpad::{Phase, Toward};
use window_test::Heard;

use super::{Program, World};

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

/// The middle of the screen, where the pointer starts and windows show.
const MIDDLE: (u32, u32) = (512, 384);

/// A window of `program`, shown under the pointer, with all it was told
/// so far heard.
fn shown(world: &mut World, program: &Program, seed: u32) {
    world.show(program, SIZE, seed);
    world.heard(program, |heard| matches!(heard, Heard::Enter(..)));
    world.told(program);
}

/// Three fingers swipe `toward` a side, through `phases`.
fn swipe(world: &mut World, toward: Toward, phases: &[Phase]) {
    for phase in phases {
        let now = world.now();
        world.desktop.swiped(now, 3, toward, *phase);
    }
    world.settle();
}

#[test]
fn fingers_scroll_by_pixels_and_stop_the_axes_they_scrolled() {
    let mut world = World::one_screen();
    let program = world.program();
    shown(&mut world, &program, 1);
    let now = world.now();
    world.desktop.scrolled(now, AxisSource::Finger, 0.0, 24.0);
    world.desktop.scrolled(now, AxisSource::Finger, 0.0, 6.5);
    // The program binds a pointer of a version that hears the stop:
    // windowd does not go on for it.
    assert!(!world.desktop.scroll_stopped(now, AxisSource::Finger));
    assert_eq!(
        world.told(&program),
        [
            Heard::Scroll { horizontal: false, by: 24.0 },
            Heard::Scroll { horizontal: false, by: 6.5 },
            Heard::ScrollStop { horizontal: false },
        ]
    );
    // Both axes, and a stop with nothing scrolled is no stop.
    world.desktop.scrolled(now, AxisSource::Finger, -3.0, 2.0);
    assert!(!world.desktop.scroll_stopped(now, AxisSource::Finger));
    assert!(!world.desktop.scroll_stopped(now, AxisSource::Finger));
    assert_eq!(
        world.told(&program),
        [
            Heard::Scroll { horizontal: true, by: -3.0 },
            Heard::Scroll { horizontal: false, by: 2.0 },
            Heard::ScrollStop { horizontal: true },
            Heard::ScrollStop { horizontal: false },
        ]
    );
}

#[test]
fn a_pinch_is_ctrl_with_the_wheel_and_a_ctrl_that_is_held_stays_the_person_s() {
    let mut world = World::one_screen();
    let program = world.program();
    shown(&mut world, &program, 2);
    let ctrl = |pressed| Heard::Key { code: u32::from(KEY_LEFTCTRL), pressed };
    let now = world.now();
    world.desktop.pinch_began(now);
    // Fingers further apart are the wheel away from the person.
    world.desktop.zoomed(now, 2);
    world.desktop.zoomed(now, -1);
    world.desktop.pinch_ended(now);
    let wheel = |turned| Heard::Wheel { horizontal: false, turned };
    assert_eq!(world.told(&program), [ctrl(true), wheel(-240), wheel(120), ctrl(false)]);
    world.key(KEY_LEFTCTRL, true);
    let now = world.now();
    world.desktop.pinch_began(now);
    world.desktop.zoomed(now, 1);
    world.desktop.pinch_ended(now);
    assert_eq!(world.told(&program), [ctrl(true), wheel(-120)]);
    world.key(KEY_LEFTCTRL, false);
    assert_eq!(world.told(&program), [ctrl(false)]);
    // Ctrl pressed in a pinch is down already, and from then it is the
    // person's: it goes up as they let go of it, not as the pinch ends.
    let now = world.now();
    world.desktop.pinch_began(now);
    world.key(KEY_LEFTCTRL, true);
    world.desktop.pinch_ended(now);
    assert_eq!(world.told(&program), [ctrl(true)]);
    world.key(KEY_LEFTCTRL, false);
    assert_eq!(world.told(&program), [ctrl(false)]);
    // Let go of in a pinch, it zooms no more.
    world.key(KEY_LEFTCTRL, true);
    let now = world.now();
    world.desktop.pinch_began(now);
    world.key(KEY_LEFTCTRL, false);
    world.desktop.zoomed(now, 1);
    world.desktop.pinch_ended(now);
    assert_eq!(world.told(&program), [ctrl(true), ctrl(false)]);
}

#[test]
fn three_fingers_sideways_switch_windows_and_coming_back_switches_none() {
    let mut world = World::one_screen();
    let (first, second, third) = (world.program(), world.program(), world.program());
    shown(&mut world, &first, 3);
    shown(&mut world, &second, 4);
    shown(&mut world, &third, 7);
    world.told(&first);
    world.told(&second);
    // Shown, then taken back.
    swipe(&mut world, Toward::Right, &[Phase::Armed, Phase::Step { back: false }]);
    swipe(&mut world, Toward::Right, &[Phase::Step { back: true }, Phase::Canceled]);
    assert!(!world.told(&first).contains(&Heard::Active(true)));
    assert!(!world.told(&second).contains(&Heard::Active(true)));
    // Lifted while armed, the window used before is chosen.
    swipe(&mut world, Toward::Right, &[Phase::Armed, Phase::Done]);
    world.heard(&second, |heard| *heard == Heard::Active(true));
    // Toward the left is the other way, to the window used longest ago;
    // and fast enough, it is chosen at once.
    swipe(&mut world, Toward::Left, &[Phase::Done]);
    world.heard(&first, |heard| *heard == Heard::Active(true));
}

#[test]
fn three_fingers_down_show_the_desktop_and_up_bring_the_windows_back() {
    let mut world = World::one_screen();
    let (first, second) = (world.program(), world.program());
    shown(&mut world, &first, 5);
    shown(&mut world, &second, 6);
    let (x, y) = MIDDLE;
    assert_ne!(world.colour(x, y), crate::screens::BACKGROUND);
    swipe(&mut world, Toward::Down, &[Phase::Armed, Phase::Done]);
    assert_eq!(world.colour(x, y), crate::screens::BACKGROUND);
    world.heard(&second, |heard| *heard == Heard::Active(false));
    // Down again, with the desktop shown, keeps what is to come back.
    swipe(&mut world, Toward::Down, &[Phase::Done]);
    // Up brings them back, the one used last in front.
    swipe(&mut world, Toward::Up, &[Phase::Done]);
    assert_ne!(world.colour(x, y), crate::screens::BACKGROUND);
    world.heard(&second, |heard| *heard == Heard::Active(true));
}
