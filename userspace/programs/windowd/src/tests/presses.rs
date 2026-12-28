// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What windowd tells authd of a press that a program asks for an
//! administrator's work by (ADR 1272). authd is this test.

use std::time::Duration;

use accounts::request::PressAsked;
use input::abi::KEY_A;
use sysapi::time::monotonic_ns;

use super::desktopd::shows;
use super::kept::closes;
use super::typed::program;
use super::who::app;
use super::{Client, Program, World, middle};
use crate::clients::Kind;
use crate::presses::Ended;

const SETTINGS: u64 = 20;
const OTHER: u64 = 21;
const SECOND: u64 = 1_000_000_000;

/// A desktop with a window of a program of `kind` in front, and one of
/// another of the person's behind it.
fn with_settings(kind: Kind) -> (World, Program) {
    let mut world = World::one_screen();
    let other = program(&mut world, OTHER, Kind::Own);
    shows(&mut world, &other, "Other");
    let settings = program(&mut world, SETTINGS, kind);
    shows(&mut world, &settings, "Settings");
    waits();
    (world, settings)
}

/// The person presses a key in the front window: its serial.
fn press(world: &mut World, program: &Program) -> u32 {
    world.tap(KEY_A);
    world.settle();
    world.ask(program, |client| client.key_press().unwrap().unwrap())
}

/// In which window, by its number, the person did what has `serial`, as authd
/// hears it.
fn window(world: &mut World, process: u64, serial: u32) -> Option<u64> {
    let asked = PressAsked { id: 1, process, serial };
    world.desktop.person_did(asked, monotonic_ns())
}

fn did(world: &mut World, process: u64, serial: u32) -> bool {
    window(world, process, serial).is_some()
}

/// The person waits longer than between the presses of a double click.
pub(super) fn waits() {
    std::thread::sleep(Duration::from_millis(600));
}

/// The person clicks at `at`: the serial of the release, by which a button of
/// `program` acts, if it was sent one.
fn clicks(world: &mut World, program: &Program, at: (i32, i32)) -> u32 {
    world.click(at.0, at.1);
    world.settle();
    world.ask(program, |client| {
        client.caught_up().unwrap();
        client.input_serial().unwrap()
    })
}

#[test]
fn a_press_leads_to_one_question_and_no_more() {
    let (mut world, settings) = with_settings(Kind::Own);
    let serial = press(&mut world, &settings);
    assert!(did(&mut world, SETTINGS, serial));
    assert!(!did(&mut world, SETTINGS, serial), "a press used twice");
    // The key came up since, by an event of its own.
    assert!(!did(&mut world, SETTINGS, serial + 1), "the release of that press");
    let next = press(&mut world, &settings);
    assert!(did(&mut world, SETTINGS, next));
}

#[test]
fn a_press_that_is_another_programs_or_old_or_made_up_is_none() {
    let (mut world, settings) = with_settings(Kind::Own);
    assert!(!did(&mut world, SETTINGS, 0), "the person did nothing yet");
    let serial = press(&mut world, &settings);
    assert!(!did(&mut world, OTHER, serial), "another program with a window");
    assert!(!did(&mut world, 99, serial), "a program with no window");
    for made_up in [0, serial - 1, serial + 1_000, u32::MAX] {
        assert!(!did(&mut world, SETTINGS, made_up), "{made_up}");
    }
    let asked = PressAsked { id: 1, process: SETTINGS, serial };
    let later = monotonic_ns() + 2 * SECOND;
    assert_eq!(world.desktop.person_did(asked, later), None, "an old one");
    assert!(did(&mut world, SETTINGS, serial), "none of these spent it");
}

#[test]
fn an_app_in_a_sandbox_and_a_program_of_roots_have_no_press_to_ask_by() {
    for kind in [app("org.example.settings"), Kind::Elevated] {
        let (mut world, settings) = with_settings(kind.clone());
        let serial = press(&mut world, &settings);
        assert!(!did(&mut world, SETTINGS, serial), "{kind:?}");
    }
}

#[test]
fn authd_hears_which_window_a_press_was_in_by_a_number_that_no_other_gets() {
    let (mut world, settings) = with_settings(Kind::Own);
    let serial = press(&mut world, &settings);
    let first = window(&mut world, SETTINGS, serial).unwrap();
    assert_ne!(first, 0);
    let serial = press(&mut world, &settings);
    assert_eq!(window(&mut world, SETTINGS, serial), Some(first), "the same window");
    assert_eq!(world.desktop.take_ended(), []);
    // The page that was unlocked in it is gone with it.
    closes(&mut world, &settings);
    assert_eq!(world.desktop.take_ended(), [Ended::Window(first)]);
    assert_eq!(world.desktop.take_ended(), [], "it is said once");
    shows(&mut world, &settings, "Settings");
    waits();
    let serial = press(&mut world, &settings);
    let next = window(&mut world, SETTINGS, serial).unwrap();
    assert!(next != 0 && next != first, "{next}");
}

#[test]
fn a_session_that_locks_ends_every_lease_and_its_windows_get_other_numbers() {
    let (mut world, settings) = with_settings(Kind::Own);
    world.desktop.lock(true, monotonic_ns());
    assert_eq!(world.desktop.take_ended(), [], "authd has heard of no window");
    world.desktop.lock(false, monotonic_ns());
    let serial = press(&mut world, &settings);
    let first = window(&mut world, SETTINGS, serial).unwrap();
    world.desktop.lock(true, monotonic_ns());
    assert_eq!(world.desktop.take_ended(), [Ended::All]);
    world.desktop.lock(false, monotonic_ns());
    let serial = press(&mut world, &settings);
    let next = window(&mut world, SETTINGS, serial).unwrap();
    assert!(next != 0 && next != first, "{next}");
    closes(&mut world, &settings);
    assert_eq!(world.desktop.take_ended(), [Ended::Window(next)]);
}

#[test]
fn a_click_through_what_another_program_shows_over_the_window_is_in_none() {
    let mut world = World::one_screen();
    let settings = program(&mut world, SETTINGS, Kind::Own);
    shows(&mut world, &settings, "Settings");
    let (left, top) = middle((320, 200));
    let at = (left as i32 + 160, top as i32 + 100);
    waits();
    let serial = clicks(&mut world, &settings, at);
    let first = window(&mut world, SETTINGS, serial).unwrap();
    assert_ne!(first, 0);
    // A menu of its own is in its window.
    world.ask(&settings, |client| client.popup((60, 40), (150, 90), 9, false)).unwrap();
    world.settle();
    let serial = clicks(&mut world, &settings, at);
    assert_eq!(window(&mut world, SETTINGS, serial), Some(first));
    world.ask(&settings, Client::end_popup).unwrap();
    // A small window has a popup beside it that says "OK" where the page has
    // its button, and lets the pointer through. The press brings the page to
    // the front before the release.
    let over = program(&mut world, OTHER, Kind::Own);
    world.show(&over, (80, 40), 8);
    world.settle();
    let corner = world.desktop.shell().windows.stacked().next().unwrap().surface_at();
    let at = (left as i32 + 20, top as i32 + 180);
    let around = (at.0 - corner.x - 30, at.1 - corner.y - 40);
    world.ask(&over, move |client| client.popup((60, 80), around, 9, false)).unwrap();
    world.ask(&over, Client::popup_lets_the_pointer_through).unwrap();
    world.settle();
    let serial = clicks(&mut world, &settings, at);
    assert_eq!(window(&mut world, SETTINGS, serial), Some(0));
    // The page lies in front now, for the person to see.
    waits();
    let serial = clicks(&mut world, &settings, at);
    assert_eq!(window(&mut world, SETTINGS, serial), Some(first));
}

#[test]
fn a_key_counts_for_no_window_that_another_programs_window_lies_over() {
    let mut world = World::one_screen();
    // A window that asked to be kept above says "Press Space to go on" over
    // the page, which opened after it and has the keyboard.
    let over = program(&mut world, OTHER, Kind::Own);
    world.show(&over, (320, 200), 8);
    world.ask(&over, |client| client.hint(|object| object.set_above(true)).unwrap());
    world.settle();
    let settings = program(&mut world, SETTINGS, Kind::Own);
    shows(&mut world, &settings, "Settings");
    let serial = press(&mut world, &settings);
    assert_eq!(window(&mut world, SETTINGS, serial), Some(0));
    // It goes while the key is down, and the program acts on the release.
    world.key(KEY_A, true);
    world.settle();
    closes(&mut world, &over);
    world.key(KEY_A, false);
    world.settle();
    let serial = world.ask(&settings, |client| {
        client.caught_up().unwrap();
        client.input_serial().unwrap()
    });
    assert_eq!(window(&mut world, SETTINGS, serial), Some(0));
    // The page lies open to the person.
    waits();
    let serial = press(&mut world, &settings);
    assert_ne!(window(&mut world, SETTINGS, serial), Some(0));
}

#[test]
fn a_double_press_on_a_window_that_goes_at_the_first_counts_for_none_under_it() {
    let mut world = World::one_screen();
    let settings = program(&mut world, SETTINGS, Kind::Own);
    shows(&mut world, &settings, "Settings");
    let (left, top) = middle((320, 200));
    let at = (left as i32 + 160, top as i32 + 100);
    let over = program(&mut world, OTHER, Kind::Own);
    // "Click twice to go on", where the page has its button.
    for by_key in [false, true] {
        waits();
        shows(&mut world, &over, "Other");
        if by_key {
            press(&mut world, &over);
        } else {
            clicks(&mut world, &over, at);
        }
        closes(&mut world, &over);
        // Nor does a third count that comes as fast.
        for _ in 0..2 {
            let serial = if by_key {
                press(&mut world, &settings)
            } else {
                clicks(&mut world, &settings, at)
            };
            assert_eq!(window(&mut world, SETTINGS, serial), Some(0), "by key: {by_key}");
        }
        waits();
        let serial = clicks(&mut world, &settings, at);
        assert_ne!(window(&mut world, SETTINGS, serial), Some(0), "by key: {by_key}");
        let serial = clicks(&mut world, &settings, at);
        assert_ne!(window(&mut world, SETTINGS, serial), Some(0), "its own double click");
    }
}

#[test]
fn a_press_where_another_window_lay_until_just_now_counts_for_none() {
    let mut world = World::one_screen();
    let settings = program(&mut world, SETTINGS, Kind::Own);
    shows(&mut world, &settings, "Settings");
    let (left, top) = middle((320, 200));
    let at = (left as i32 + 160, top as i32 + 100);
    let over = program(&mut world, OTHER, Kind::Own);
    for by_key in [false, true] {
        let does = |world: &mut World| {
            let serial =
                if by_key { press(world, &settings) } else { clicks(world, &settings, at) };
            window(world, SETTINGS, serial)
        };
        waits();
        // The person's pointer is on its button, and it goes.
        shows(&mut world, &over, "Other");
        world.point(at.0, at.1);
        waits();
        closes(&mut world, &over);
        assert_eq!(does(&mut world), Some(0), "by key: {by_key}");
        waits();
        assert_ne!(does(&mut world), Some(0), "by key: {by_key}");
    }
}

#[test]
fn a_press_before_the_session_locked_unlocks_no_page_after_it() {
    let (mut world, settings) = with_settings(Kind::Own);
    let serial = press(&mut world, &settings);
    world.desktop.lock(true, monotonic_ns());
    assert_eq!(window(&mut world, SETTINGS, serial), Some(0), "asked about while it is locked");
    world.desktop.lock(false, monotonic_ns());
    let serial = press(&mut world, &settings);
    assert_ne!(window(&mut world, SETTINGS, serial), Some(0));
}
