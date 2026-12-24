// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a touchpad's fingers come to on the desktop (ADR 1132):
//! scrolling without notches and its stop, a pinch as Ctrl with the
//! wheel, and the swipes of three fingers through the windows, to the
//! desktop and back. With desktopd, the desk that three fingers clear and
//! bring back, the desktops that follow four, and the swipes that a game
//! keeps; the views that follow fingers are in `panels/swiped.rs`. The
//! touchpad's own rules are the `touchpad` library's, tested there.

use input::abi::{KEY_D, KEY_ENTER, KEY_LEFT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_RIGHT, KEY_Z};
use smithay::backend::input::AxisSource;
use touchpad::{
    Act, Axis, Contact, Engine, FLICK, Frame, Phase, SWIPE_BEGINS_AT, Settings, Surface, Toward,
};
use window_protocols::client::ShellPressed;
use window_protocols::shell::{Key, Phase as Pressed};
use window_test::Heard;

use super::desks::{SUPER_CTRL, active};
use super::desktopd::Desktopd;
use super::direct::fills;
use super::moving::{Shot, frames, is_at_rest, press, window_at};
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

#[test]
fn three_fingers_up_bring_no_window_back_that_was_minimized_on_another_desktop() {
    let mut world = World::one_screen();
    let program = world.program();
    shown(&mut world, &program, 5);
    swipe(&mut world, Toward::Down, &[Phase::Done]);
    press(&mut world, &SUPER_CTRL, KEY_D);
    world.settle();
    swipe(&mut world, Toward::Up, &[Phase::Done]);
    assert!(!active(&mut world, &program));
    press(&mut world, &SUPER_CTRL, KEY_LEFT);
    world.settle();
    let (x, y) = MIDDLE;
    assert_eq!(world.colour(x, y), crate::screens::BACKGROUND);
    assert!(!active(&mut world, &program));
}

/// `fingers` fingers go from the start of a swipe `toward` a side to `at` of
/// its way, and lift there at `speed`; none is said if they do not lift.
fn swipes(world: &mut World, (fingers, toward): (usize, Toward), at: f64, speed: Option<f64>) {
    let share = |at: f64| SWIPE_BEGINS_AT + at * 2.0 * (1.0 - SWIPE_BEGINS_AT);
    let now = world.now();
    for at in [0.0, at / 2.0, at] {
        world.desktop.swipe_moved(now, fingers, toward, share(at));
    }
    world.desktop.swipe_ended(now, share(at), speed);
    world.settle();
}

/// Slowly enough to be no flick.
const SLOW: Option<f64> = Some(0.0);

#[test]
fn with_desktopd_three_down_clear_the_desk_and_three_up_bring_it_back_and_open_nothing() {
    let mut world = World::one_screen();
    let program = window_at(&mut world, (60, 60), 7);
    let desktopd = Desktopd::on(&mut world);
    let before = Shot::of(&mut world, 0);
    let keys = |world: &mut World| {
        let pressed = desktopd.pressed(world);
        pressed.iter().map(|pressed| (pressed.key, pressed.phase)).collect::<Vec<_>>()
    };
    // Not far enough, or back again.
    for (at, speed) in [(0.4, SLOW), (0.9, Some(-FLICK)), (0.9, None)] {
        swipes(&mut world, (3, Toward::Down), at, speed);
        assert_eq!(before, Shot::of(&mut world, 0), "{at} {speed:?}");
        assert_eq!(keys(&mut world), []);
    }
    for (at, speed) in [(0.6, SLOW), (0.2, Some(FLICK))] {
        swipes(&mut world, (3, Toward::Down), at, speed);
        let cleared = Shot::of(&mut world, 0);
        assert_ne!(before, cleared, "{at} {speed:?}");
        assert!(!active(&mut world, &program));
        // As with the key, desktopd hears that the desk is there.
        assert_eq!(keys(&mut world), [(Key::Desk, Pressed::Pressed)]);
        // Down once more clears nothing, and brings nothing back.
        swipes(&mut world, (3, Toward::Down), at, speed);
        assert_eq!(cleared, Shot::of(&mut world, 0));
        swipes(&mut world, (3, Toward::Up), 0.4, SLOW);
        assert_eq!(cleared, Shot::of(&mut world, 0));
        swipes(&mut world, (3, Toward::Up), at, speed);
        assert_eq!(before, Shot::of(&mut world, 0));
        assert_eq!(keys(&mut world), []);
    }
    // The windows are there: up opens the view now.
    swipes(&mut world, (3, Toward::Up), 0.6, SLOW);
    assert_eq!(keys(&mut world), [(Key::Spread, Pressed::Pressed)]);
    // What the key clears, the fingers bring back.
    press(&mut world, &[KEY_LEFTMETA], KEY_D);
    world.settle();
    assert_ne!(before, Shot::of(&mut world, 0));
    swipes(&mut world, (3, Toward::Up), 0.6, SLOW);
    assert_eq!(before, Shot::of(&mut world, 0));
}

/// A desktopd, and a window on each of two desktops with the first showing.
/// Returns how each of the two looks as well.
fn two_desks(motion: bool) -> (World, Desktopd, [Program; 2], [Shot; 2]) {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let first = window_at(&mut world, (60, 60), 7);
    press(&mut world, &SUPER_CTRL, KEY_D);
    world.settle();
    let second = window_at(&mut world, (300, 200), 8);
    let two = Shot::of(&mut world, 0);
    press(&mut world, &SUPER_CTRL, KEY_LEFT);
    world.settle();
    let one = Shot::of(&mut world, 0);
    world.motion(motion);
    is_at_rest(&mut world);
    (world, desktopd, [first, second], [one, two])
}

#[test]
fn with_desktopd_the_desktops_follow_four_fingers_and_the_nearer_one_shows_as_they_lift() {
    let (mut world, _desktopd, _programs, [one, two]) = two_desks(true);
    let shot = |world: &mut World| Shot::of(world, 0);
    let now = world.now();
    let at = |at: f64| SWIPE_BEGINS_AT + at * 2.0 * (1.0 - SWIPE_BEGINS_AT);
    world.desktop.swipe_moved(now, 4, Toward::Left, at(0.0));
    world.settle();
    assert_eq!(one, shot(&mut world));
    world.desktop.swipe_moved(now, 4, Toward::Left, at(0.4));
    world.settle();
    let partly = shot(&mut world);
    assert!(partly != one && partly != two);
    world.desktop.swipe_ended(now, at(0.4), SLOW);
    frames(&mut world);
    assert_eq!(one, shot(&mut world), "less than half of the way goes back");
    let ends = [
        (Toward::Left, 0.6, SLOW, &two),
        (Toward::Right, 0.2, Some(FLICK), &one),
        (Toward::Left, 0.8, Some(-FLICK), &one),
        (Toward::Left, 0.8, None, &one),
        // At an end of the row it gives, and comes back.
        (Toward::Right, 1.0, Some(FLICK), &one),
        (Toward::Left, 0.6, SLOW, &two),
        (Toward::Left, 1.0, Some(FLICK), &two),
    ];
    for (toward, at, speed, shows) in ends {
        swipes(&mut world, (4, toward), at, speed);
        frames(&mut world);
        assert_eq!(*shows, shot(&mut world), "{toward:?} {at} {speed:?}");
        is_at_rest(&mut world);
    }
}

#[test]
fn a_swipe_that_moves_the_windows_puts_the_windows_offered_after_a_snap_away() {
    for (fingers, toward) in [(4, Toward::Left), (3, Toward::Down)] {
        let (mut world, _desktopd, [first, _second], _) = two_desks(true);
        let _other = window_at(&mut world, (300, 200), 9);
        press(&mut world, &[KEY_LEFTMETA], KEY_RIGHT);
        world.settle();
        assert_eq!(world.desktop.picture_places().len(), 1);
        let now = world.now();
        world.desktop.swipe_moved(now, fingers, toward, SWIPE_BEGINS_AT);
        world.desktop.swipe_moved(now, fingers, toward, 1.2);
        if fingers == 3 {
            world.desktop.swipe_ended(now, 1.2, SLOW);
        }
        assert!(world.desktop.picture_places().is_empty(), "{fingers} {toward:?}");
        world.desktop.swipe_ended(now, 1.2, SLOW);
        is_at_rest(&mut world);
        // Enter chooses nothing of what was offered.
        world.tap(KEY_ENTER);
        world.settle();
        assert!(!active(&mut world, &first), "{fingers} {toward:?}");
    }
}

#[test]
fn what_is_offered_or_picked_for_a_window_goes_with_its_desktop() {
    for opens in [KEY_RIGHT, KEY_Z] {
        let (mut world, _desktopd, _programs, _) = two_desks(false);
        let _other = window_at(&mut world, (300, 200), 9);
        press(&mut world, &[KEY_LEFTMETA], opens);
        world.settle();
        assert!(world.desktop.shows_a_panel());
        let windows = &mut world.desktop.shell_mut().windows;
        let screen = windows.screens()[0].0.clone();
        windows.show_desk(&screen, 1);
        world.settle();
        assert!(!world.desktop.shows_a_panel(), "{opens}");
    }
}

#[test]
fn on_a_still_desktop_four_fingers_change_the_desktop_as_they_lift() {
    let (mut world, _desktopd, _programs, [one, two]) = two_desks(false);
    let now = world.now();
    world.desktop.swipe_moved(now, 4, Toward::Left, 1.0);
    world.settle();
    assert_eq!(one, Shot::of(&mut world, 0));
    world.desktop.swipe_ended(now, 1.2, SLOW);
    world.settle();
    is_at_rest(&mut world);
    assert_eq!(two, Shot::of(&mut world, 0));
    for (at, speed) in [(0.3, SLOW), (0.9, None)] {
        swipes(&mut world, (4, Toward::Right), at, speed);
        is_at_rest(&mut world);
        assert_eq!(two, Shot::of(&mut world, 0));
    }
}

#[test]
fn a_session_that_locks_under_four_fingers_has_the_desktop_that_showed() {
    let (mut world, _desktopd, _programs, [one, two]) = two_desks(true);
    let now = world.now();
    world.desktop.swipe_moved(now, 4, Toward::Left, 1.2);
    world.settle();
    world.desktop.lock(true, now);
    world.settle();
    world.desktop.swipe_moved(now, 4, Toward::Left, 1.4);
    world.desktop.lock(false, now);
    world.desktop.swipe_moved(now, 4, Toward::Left, 1.6);
    world.desktop.swipe_ended(now, 1.6, Some(FLICK));
    is_at_rest(&mut world);
    assert_eq!(one, Shot::of(&mut world, 0));
    swipes(&mut world, (4, Toward::Left), 0.8, SLOW);
    is_at_rest(&mut world);
    assert_eq!(two, Shot::of(&mut world, 0));
}

#[test]
fn a_full_screen_window_that_has_the_pointer_to_itself_keeps_every_swipe_away() {
    let mut world = World::one_screen();
    let other = world.program();
    world.show(&other, SIZE, 9);
    let game = world.program();
    fills(&mut world, &game, 7);
    let desktopd = Desktopd::on(&mut world);
    press(&mut world, &SUPER_CTRL, KEY_D);
    press(&mut world, &SUPER_CTRL, KEY_LEFT);
    world.settle();
    world.motion(true);
    is_at_rest(&mut world);
    world.ask(&game, |client| client.lock(false)).unwrap();
    world.heard(&game, |heard| *heard == Heard::Locked(true));
    world.told(&game);
    desktopd.pressed(&mut world);
    let before = Shot::of(&mut world, 0);
    for toward in [Toward::Up, Toward::Down, Toward::Left, Toward::Right] {
        for fingers in [3, 4] {
            swipes(&mut world, (fingers, toward), 0.9, SLOW);
        }
        let now = world.now();
        world.desktop.swipe_moved(now, 3, toward, 1.0);
        swipe(&mut world, toward, &[Phase::Armed, Phase::Step { back: false }, Phase::Done]);
        world.desktop.swipe_ended(now, 1.0, SLOW);
        frames(&mut world);
        assert!(desktopd.pressed(&mut world).is_empty(), "{toward:?}");
        assert_eq!(before, Shot::of(&mut world, 0), "{toward:?}");
    }
    assert_eq!(world.told(&game), []);
}

#[test]
fn a_swipe_that_begins_without_desktopd_stays_what_it_is_without() {
    let mut world = World::one_screen();
    let program = window_at(&mut world, (60, 60), 7);
    let before = Shot::of(&mut world, 0);
    let now = world.now();
    world.desktop.swipe_moved(now, 3, Toward::Down, 0.5);
    let desktopd = Desktopd::on(&mut world);
    world.desktop.swipe_moved(now, 3, Toward::Down, 1.2);
    swipe(&mut world, Toward::Down, &[Phase::Armed, Phase::Done]);
    world.desktop.swipe_ended(now, 1.2, SLOW);
    world.settle();
    assert_ne!(before, Shot::of(&mut world, 0));
    // The next is desktopd's.
    swipes(&mut world, (3, Toward::Up), 0.9, SLOW);
    assert_eq!(before, Shot::of(&mut world, 0));
    assert!(active(&mut world, &program));
    assert!(desktopd.pressed(&mut world).is_empty());
}

/// `fingers` fingers side by side on a touchpad go `by` millimeters in 30
/// frames of 8 milliseconds and lift, as the touchpad's engine has it.
fn strokes(world: &mut World, fingers: usize, by: (f64, f64)) {
    let axis = |mm: i32| Axis { min: 0, max: mm * 10, per_mm: 10 };
    let (x, y) = (axis(120), axis(80));
    let surface = Surface { x, y, slots: 5, clickpad: true, semi_mt: false, top_buttons: false };
    let mut engine = Engine::new(surface, Settings::default());
    let start = world.now();
    for frame in 0..=31_u32 {
        let along = f64::from(frame.min(30)) / 30.0;
        let unit = |mm: f64| (mm * 10.0) as i32;
        let finger = |slot: usize| Contact {
            slot,
            id: slot as i32 + 1,
            x: unit(30.0 + 15.0 * slot as f64 + by.0 * along),
            y: unit(40.0 + by.1 * along),
            palm: false,
        };
        let contacts: Vec<Contact> = (0..fingers).map(finger).collect();
        let contacts = if frame <= 30 { contacts } else { Vec::new() };
        let time_ns = start + u64::from(frame) * 8_000_000;
        let (fingers, mut acts) = (contacts.len(), Vec::new());
        engine.frame(&Frame { time_ns, contacts, fingers, buttons: 0 }, &mut acts);
        for act in acts {
            match act {
                Act::Swipe { fingers, toward, phase } => {
                    world.desktop.swiped(time_ns, fingers, toward, phase);
                }
                Act::SwipeMoved { fingers, toward, share } => {
                    world.desktop.swipe_moved(time_ns, fingers, toward, share);
                }
                Act::SwipeEnded { share, speed, .. } => {
                    world.desktop.swipe_ended(time_ns, share, speed);
                }
                other => panic!("{other:?}"),
            }
        }
    }
    world.settle();
}

#[test]
fn what_a_touchpad_makes_of_its_fingers_drives_the_desktop() {
    let (mut world, desktopd, _programs, [one, two]) = two_desks(true);
    let keys = |world: &mut World| {
        let pressed = desktopd.pressed(world);
        let key = |pressed: &ShellPressed| (pressed.key, pressed.phase, pressed.number);
        pressed.iter().map(key).collect::<Vec<_>>()
    };
    strokes(&mut world, 4, (-30.0, 0.0));
    is_at_rest(&mut world);
    assert_eq!(two, Shot::of(&mut world, 0));
    strokes(&mut world, 4, (30.0, 0.0));
    is_at_rest(&mut world);
    assert_eq!(one, Shot::of(&mut world, 0));
    strokes(&mut world, 3, (0.0, 30.0));
    frames(&mut world);
    let cleared = Shot::of(&mut world, 0);
    assert!(cleared != one && cleared != two);
    assert_eq!(keys(&mut world), [(Key::Desk, Pressed::Pressed, 0)]);
    strokes(&mut world, 3, (0.0, -30.0));
    frames(&mut world);
    assert_eq!(one, Shot::of(&mut world, 0));
    assert_eq!(keys(&mut world), []);
    strokes(&mut world, 3, (0.0, -30.0));
    strokes(&mut world, 4, (0.0, -30.0));
    let views = [Key::Spread, Key::Overview].map(|key| (key, Pressed::Pressed, 0));
    assert_eq!(keys(&mut world), views);
}
