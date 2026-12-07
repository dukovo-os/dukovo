// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboard's aids as the desktop has them (ADRs 0889 and 0893):
//! what a program and windowd's own keys are told of a modifier that
//! sticky keys hold, when a key counts with slow keys, and what the
//! number pad does to the pointer with mouse keys.

use input::abi::{
    BTN_LEFT, BTN_RIGHT, KEY_A, KEY_B, KEY_C, KEY_ESC, KEY_F4, KEY_KP0, KEY_KP2, KEY_KP5, KEY_KP6,
    KEY_KP7, KEY_KPDOT, KEY_KPMINUS, KEY_KPPLUS, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA,
    KEY_LEFTSHIFT, KEY_NUMLOCK, KEY_RIGHTSHIFT, KEY_TAB,
};
use window_test::Heard;

use super::seeing::{point_to, set};
use super::{Program, World};
use crate::settings::Choice;

fn key(code: u16, pressed: bool) -> Heard {
    Heard::Key { code: u32::from(code), pressed }
}

fn button(code: u16, pressed: bool) -> Heard {
    Heard::Button { code: u32::from(code), pressed }
}

/// The keys and the buttons `program` was told of, up to `last`.
fn heard(world: &mut World, program: &Program, last: Heard) -> Vec<Heard> {
    let heard = world.heard(program, move |heard| *heard == last);
    let ours = |heard: &Heard| matches!(heard, Heard::Key { .. } | Heard::Button { .. });
    heard.into_iter().filter(ours).collect()
}

/// A desktop with one window, which has the keyboard, set as `text`
/// says.
fn with_window(text: &str) -> (World, Program) {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    set(&mut world, text);
    (world, program)
}

/// Has `ms` milliseconds pass, a turn of windowd's loop at a time.
fn pass(world: &mut World, ms: u64) {
    for _ in 0..ms / 2 {
        world.turn();
    }
}

#[test]
fn a_modifier_sticky_keys_hold_is_held_for_a_program_and_for_windowd_s_own_keys() {
    let (mut world, program) = with_window(r#"{"keyboard": {"sticky_keys": true}}"#);
    // Ctrl, and then C: the program sees Ctrl held as C goes down.
    world.tap(KEY_LEFTCTRL);
    world.tap(KEY_C);
    world.tap(KEY_A);
    assert_eq!(
        heard(&mut world, &program, key(KEY_A, false)),
        [
            key(KEY_LEFTCTRL, true),
            key(KEY_C, true),
            key(KEY_LEFTCTRL, false),
            key(KEY_C, false),
            key(KEY_A, true),
            key(KEY_A, false),
        ]
    );
    // Alt, and then F4: the window is asked to close, as by the two
    // held together, and F4 is no key of the program's.
    world.tap(KEY_LEFTALT);
    world.tap(KEY_F4);
    world.heard(&program, |heard| *heard == Heard::Close);
    world.tap(KEY_B);
    let after = heard(&mut world, &program, key(KEY_B, false));
    assert_eq!(after, [key(KEY_LEFTALT, false), key(KEY_B, true), key(KEY_B, false)]);
    // Super pressed three times is held, locked and let go with no
    // key between: Super alone, which shows the list of windows. The
    // list has the keys until Esc closes it.
    for _ in 0..3 {
        world.tap(KEY_LEFTMETA);
    }
    world.tap(KEY_ESC);
    world.tap(KEY_A);
    let after = heard(&mut world, &program, key(KEY_A, false));
    assert_eq!(
        after,
        [key(KEY_LEFTMETA, true), key(KEY_LEFTMETA, false), key(KEY_A, true), key(KEY_A, false)]
    );
}

#[test]
fn alt_and_then_tab_goes_to_the_window_used_before() {
    let (mut world, first) = with_window(r#"{"keyboard": {"sticky_keys": true}}"#);
    let second = world.program();
    world.show(&second, (320, 200), 8);
    world.heard(&first, |heard| *heard == Heard::Keyboard(false));
    // Tab takes the Alt that held for it: the list of windows shows
    // and, Alt let go, chooses.
    world.tap(KEY_LEFTALT);
    world.tap(KEY_TAB);
    world.heard(&first, |heard| *heard == Heard::Keyboard(true));
    // Locked, Alt keeps the list open from Tab to Tab, until it is
    // pressed again.
    world.tap(KEY_LEFTALT);
    world.tap(KEY_LEFTALT);
    world.tap(KEY_TAB);
    world.tap(KEY_TAB);
    world.tap(KEY_LEFTALT);
    world.tap(KEY_A);
    let told = heard(&mut world, &first, key(KEY_A, false));
    assert_eq!(told[told.len() - 2..], [key(KEY_A, true), key(KEY_A, false)], "{told:?}");
}

#[test]
fn shift_five_times_turns_sticky_keys_on_and_off_and_the_person_s_file_keeps_it() {
    let (mut world, program) = with_window("{}");
    for _ in 0..5 {
        world.tap(KEY_LEFTSHIFT);
    }
    world.settle();
    assert_eq!(world.desktop.chose(), [Choice::of("keyboard", "sticky_keys", true)]);
    // On: Ctrl holds for the next key.
    world.tap(KEY_LEFTCTRL);
    world.tap(KEY_C);
    let told = heard(&mut world, &program, key(KEY_C, false));
    let ends = [key(KEY_LEFTCTRL, true), key(KEY_C, true), key(KEY_LEFTCTRL, false)];
    assert_eq!(told[told.len() - 4..told.len() - 1], ends);
    // Off again, with either Shift, and nothing is left held.
    for _ in 0..5 {
        world.tap(KEY_RIGHTSHIFT);
    }
    world.settle();
    assert_eq!(world.desktop.chose(), [Choice::of("keyboard", "sticky_keys", false)]);
    world.tap(KEY_LEFTCTRL);
    world.tap(KEY_C);
    let told = heard(&mut world, &program, key(KEY_C, false));
    let ends =
        [key(KEY_LEFTCTRL, true), key(KEY_LEFTCTRL, false), key(KEY_C, true), key(KEY_C, false)];
    assert_eq!(told[told.len() - 4..], ends);
    let shifts = |pressed: bool| {
        let shift = key(KEY_RIGHTSHIFT, pressed);
        told.iter().filter(|heard| **heard == shift).count()
    };
    assert_eq!(shifts(true), shifts(false), "{told:?}");
}

#[test]
fn with_slow_keys_a_key_is_one_once_it_has_been_held_for_the_delay() {
    let (mut world, program) =
        with_window(r#"{"keyboard": {"slow_keys": true, "slow_keys_delay_ms": 300}}"#);
    // Brushed for a tenth of a second, a key is none.
    world.key(KEY_A, true);
    pass(&mut world, 100);
    world.key(KEY_A, false);
    // Held, it goes down when the delay is over, by itself.
    world.key(KEY_B, true);
    pass(&mut world, 280);
    world.key(KEY_C, true);
    pass(&mut world, 40);
    world.key(KEY_C, false);
    world.key(KEY_B, false);
    world.settle();
    assert_eq!(
        heard(&mut world, &program, key(KEY_B, false)),
        [key(KEY_B, true), key(KEY_B, false)]
    );
    // So for windowd's own keys: Alt and F4 brushed close nothing.
    world.key(KEY_LEFTALT, true);
    world.tap(KEY_F4);
    world.key(KEY_LEFTALT, false);
    world.key(KEY_LEFTALT, true);
    pass(&mut world, 320);
    world.key(KEY_F4, true);
    pass(&mut world, 320);
    world.key(KEY_F4, false);
    world.key(KEY_LEFTALT, false);
    let told = world.heard(&program, |heard| *heard == key(KEY_LEFTALT, false));
    assert_eq!(told.iter().filter(|heard| **heard == Heard::Close).count(), 1, "{told:?}");
}

#[test]
fn with_mouse_keys_the_number_pad_moves_the_pointer_and_presses_its_buttons() {
    let (mut world, program) = with_window(r#"{"keyboard": {"mouse_keys": true}}"#);
    // Over the window, which is in the screen's middle.
    point_to(&mut world, 500.0, 380.0);
    world.tap(KEY_KP6);
    assert_eq!(world.desktop.pointer_at(), (501.0, 380.0));
    world.tap(KEY_KP7);
    assert_eq!(world.desktop.pointer_at(), (500.0, 379.0));
    // Held past the keyboard's delay the pointer moves on by itself,
    // slowly at first: in half a second after the quarter the delay
    // is, some 58 points.
    world.key(KEY_KP2, true);
    pass(&mut world, 240);
    assert_eq!(world.desktop.pointer_at(), (500.0, 380.0));
    pass(&mut world, 510);
    world.key(KEY_KP2, false);
    let (x, y) = world.desktop.pointer_at();
    assert!(x == 500.0 && (425.0..450.0).contains(&y), "({x}, {y})");
    pass(&mut world, 100);
    assert_eq!(world.desktop.pointer_at(), (x, y));
    // Five clicks the chosen button, and the pad's keys are no keys
    // of the program's.
    world.tap(KEY_KP5);
    world.tap(KEY_KPMINUS);
    world.tap(KEY_KP5);
    // Zero holds it across a move, and the period lets it go.
    world.tap(KEY_KP0);
    world.tap(KEY_KP6);
    world.tap(KEY_KPDOT);
    world.tap(KEY_A);
    assert_eq!(
        heard(&mut world, &program, key(KEY_A, false)),
        [
            button(BTN_LEFT, true),
            button(BTN_LEFT, false),
            button(BTN_RIGHT, true),
            button(BTN_RIGHT, false),
            button(BTN_RIGHT, true),
            button(BTN_RIGHT, false),
            key(KEY_A, true),
            key(KEY_A, false),
        ]
    );
    assert_eq!(world.desktop.pointer_at(), (x + 1.0, y));
    // With Ctrl held a key of the pad is a key like any.
    world.chord(KEY_LEFTCTRL, KEY_KPPLUS);
    let told = heard(&mut world, &program, key(KEY_LEFTCTRL, false));
    assert_eq!(told[1..3], [key(KEY_KPPLUS, true), key(KEY_KPPLUS, false)]);
}

#[test]
fn alt_left_shift_and_num_lock_give_the_pad_to_the_pointer_and_back() {
    let (mut world, program) = with_window("{}");
    let turn = |world: &mut World| {
        world.key(KEY_LEFTALT, true);
        world.chord(KEY_LEFTSHIFT, KEY_NUMLOCK);
        world.key(KEY_LEFTALT, false);
        world.settle();
        world.desktop.chose()
    };
    assert_eq!(turn(&mut world), [Choice::of("keyboard", "mouse_keys", true)]);
    point_to(&mut world, 500.0, 380.0);
    // The held button is let go when mouse keys go off.
    world.tap(KEY_KP0);
    assert_eq!(turn(&mut world), [Choice::of("keyboard", "mouse_keys", false)]);
    world.tap(KEY_KP6);
    assert_eq!(world.desktop.pointer_at(), (500.0, 380.0));
    // Num Lock of the chord is no key of the program's, and the lock
    // stays as it was.
    let told = heard(&mut world, &program, key(KEY_KP6, false));
    assert!(!told.contains(&key(KEY_NUMLOCK, true)), "{told:?}");
    assert!(!told.contains(&key(KEY_NUMLOCK, false)), "{told:?}");
    let ends = [
        button(BTN_LEFT, true),
        key(KEY_LEFTALT, true),
        key(KEY_LEFTSHIFT, true),
        button(BTN_LEFT, false),
        key(KEY_LEFTSHIFT, false),
        key(KEY_LEFTALT, false),
        key(KEY_KP6, true),
        key(KEY_KP6, false),
    ];
    assert_eq!(told[told.len() - ends.len()..], ends, "{told:?}");
}
