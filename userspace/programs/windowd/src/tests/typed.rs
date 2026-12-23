// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The word of which shell an Enter went to (`dukovo_typed_v1`): who is
//! offered it, and which keys count.

use std::os::unix::net::UnixStream;

use display::loan::reader::{Named, Typed as BrailleKey};
use input::abi::{KEY_A, KEY_ENTER, KEY_KPENTER};
use sysapi::time::monotonic_ns;

use super::seeing::set;
use super::who::app;
use super::{PERSON, Program, World};
use crate::clients::{Kind, Who};

/// The process of the terminal the system started, and the file number
/// of one of its pseudo-terminals.
const TERMINAL: u64 = 40;
const SHELL: u64 = 0x1_0000_0009;

/// Starts a program of `kind` that is the process `process`.
pub(super) fn program(world: &mut World, process: u64, kind: Kind) -> Program {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let user = if kind.elevated() { 0 } else { PERSON };
    world.desktop.take_in(ours, Who { user, process, kind }).unwrap();
    Program::on(theirs)
}

/// A desktop whose terminal has a window with the keyboard.
fn with_terminal() -> (World, Program) {
    let mut world = World::one_screen();
    world.desktop.typed_keys().add_terminal(TERMINAL);
    let terminal = program(&mut world, TERMINAL, Kind::Own);
    world.show(&terminal, (320, 200), 7);
    (world, terminal)
}

/// Has `terminal` say that the last press of a key it was sent went to
/// its shell, and asks whether the person typed a line there.
fn said(world: &mut World, terminal: &Program) -> bool {
    world.settle();
    world.ask(terminal, |client| {
        let serial = client.key_press().unwrap().unwrap();
        client.say_entered(serial, SHELL).unwrap();
    });
    world.desktop.typed_keys().take(TERMINAL, SHELL, monotonic_ns())
}

#[test]
fn a_terminal_the_system_started_is_offered_the_word_and_no_other_program() {
    let mut world = World::one_screen();
    world.desktop.typed_keys().add_terminal(TERMINAL);
    let cases = [
        (TERMINAL, Kind::Own, true),
        (TERMINAL + 1, Kind::Own, false),
        (TERMINAL, app("org.example.terminal"), false),
        (TERMINAL, Kind::Elevated, false),
    ];
    for (process, kind, offered) in cases {
        let program = program(&mut world, process, kind.clone());
        let globals = world.ask(&program, |client| client.offered());
        assert_eq!(globals.iter().any(|name| name == "dukovo_typed_v1"), offered, "{kind:?}");
    }
}

#[test]
fn a_terminal_that_connects_before_windowd_hears_of_it_is_offered_the_word_then() {
    let mut world = World::one_screen();
    let terminal = program(&mut world, TERMINAL, Kind::Own);
    world.show(&terminal, (320, 200), 7);
    let offered = |client: &mut window_test::Client| {
        client.offered().iter().filter(|name| *name == "dukovo_typed_v1").count()
    };
    assert_eq!(world.ask(&terminal, offered), 0);
    world.desktop.typed_keys().add_terminal(TERMINAL);
    world.desktop.typed_keys().add_terminal(TERMINAL);
    world.tap(KEY_ENTER);
    assert!(said(&mut world, &terminal));
    assert_eq!(world.ask(&terminal, offered), 1);
}

#[test]
fn a_terminal_that_ended_is_forgotten() {
    let mut world = World::one_screen();
    let named = |world: &mut World| {
        // A program that passes for the first terminal sees its global.
        let program = program(world, TERMINAL, Kind::Own);
        let globals = world.ask(&program, |client| client.offered());
        globals.iter().filter(|name| *name == "dukovo_typed_v1").count()
    };
    let typed = world.desktop.typed_keys();
    typed.add_terminal(TERMINAL);
    typed.add_terminal(TERMINAL + 1);
    assert_eq!(typed.terminals().collect::<Vec<_>>(), [TERMINAL, TERMINAL + 1]);
    assert_eq!(named(&mut world), 1);

    // Whoever asks is told only of those that run, and the next one that
    // starts takes what is left of the others away.
    let typed = world.desktop.typed_keys();
    typed.running(|process| process != TERMINAL);
    assert_eq!(typed.terminals().collect::<Vec<_>>(), [TERMINAL + 1]);
    typed.add_terminal(TERMINAL + 2);
    typed.running(|_| true);
    assert_eq!(typed.terminals().collect::<Vec<_>>(), [TERMINAL + 1, TERMINAL + 2]);
    assert_eq!(named(&mut world), 0);
}

#[test]
fn an_enter_of_a_key_is_taken_once() {
    let (mut world, terminal) = with_terminal();
    for code in [KEY_ENTER, KEY_KPENTER] {
        world.tap(code);
        assert!(said(&mut world, &terminal));
        assert!(!world.desktop.typed_keys().take(TERMINAL, SHELL, monotonic_ns()));
    }
}

#[test]
fn another_key_is_no_enter() {
    let (mut world, terminal) = with_terminal();
    world.tap(KEY_A);
    assert!(!said(&mut world, &terminal));
}

#[test]
fn an_enter_of_a_braille_display_is_passed_over() {
    let (mut world, terminal) = with_terminal();
    let now = world.now();
    let enter = BrailleKey { key: Named::Enter, shift: false, ctrl: false, alt: false };
    world.desktop.typed(now, enter);
    assert!(!said(&mut world, &terminal));
}

#[test]
fn an_enter_held_down_counts_for_its_first_press_alone() {
    let (mut world, terminal) = with_terminal();
    world.key(KEY_ENTER, true);
    assert!(said(&mut world, &terminal));
    world.key(KEY_ENTER, true);
    assert!(!said(&mut world, &terminal));
    world.key(KEY_ENTER, false);
}

#[test]
fn an_enter_held_for_slow_keys_delay_counts() {
    let (mut world, terminal) = with_terminal();
    set(&mut world, r#"{"keyboard": {"slow_keys": true, "slow_keys_delay_ms": 100}}"#);
    world.key(KEY_ENTER, true);
    for _ in 0..100 {
        world.turn();
    }
    assert!(said(&mut world, &terminal));
    world.key(KEY_ENTER, false);
}

#[test]
fn a_program_that_was_not_added_cannot_say_where_enter_went() {
    let mut world = World::one_screen();
    let other = program(&mut world, TERMINAL, Kind::Own);
    world.show(&other, (320, 200), 7);
    world.tap(KEY_ENTER);
    world.settle();
    let refused = world.ask(&other, |client| {
        let serial = client.key_press().unwrap().unwrap();
        client.say_entered(serial, SHELL)
    });
    assert!(refused.is_err());
    assert!(!world.desktop.typed_keys().take(TERMINAL, SHELL, monotonic_ns()));
}

#[cfg(feature = "test-input")]
#[test]
fn an_enter_of_the_test_input_counts_as_a_key_s_does() {
    let (mut world, terminal) = with_terminal();
    let tester = super::test_input::start(&mut world);
    super::test_input::send(&mut world, &tester, |driver| {
        for down in [true, false] {
            driver.input().key(u32::from(KEY_ENTER), down).unwrap();
        }
    })
    .unwrap();
    assert!(said(&mut world, &terminal));
}
