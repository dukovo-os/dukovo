// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The buttons that apps have on their pages in Settings (ADR 1273), on the
//! whole desktop: whose press counts, and what the app hears. bundled is this
//! test.

use display::screen_link::{Opens, Says};
use input::abi::KEY_A;
use manifest::bundle::permissions::at_use::{Ask, Told as Asked};
use sysapi::time::monotonic_ns;
use window_protocols::client::{GlobalShortcuts, ShortcutTold as Told};

use super::desktopd::shows;
use super::presses::waits;
use super::typed::program;
use super::who::app;
use super::{Program, World};
use crate::clients::Kind;

const WATER: &str = "org.example.water";
const NOTES: &str = "org.example.notes";
const SETTINGS: u64 = 20;
const OTHER: u64 = 21;
const RUNS: u64 = 30;
const SECOND: u64 = 1_000_000_000;

/// A desktop with Settings in front.
fn with_settings() -> (World, Program) {
    let mut world = World::one_screen();
    let settings = program(&mut world, SETTINGS, Kind::Own);
    shows(&mut world, &settings, "Settings");
    waits();
    (world, settings)
}

/// The app `id` as the process `process`, which hears of its commands.
fn hears(world: &mut World, id: &str, process: u64) -> (Program, GlobalShortcuts) {
    let program = program(world, process, app(id));
    let shortcuts = world.ask(&program, |client| {
        let shortcuts = client.proposes_shortcuts().unwrap();
        client.caught_up().unwrap();
        shortcuts
    });
    world.settle();
    (program, shortcuts)
}

/// The person presses a key in the front window: its serial.
fn press(world: &mut World, program: &Program) -> u32 {
    world.tap(KEY_A);
    world.settle();
    world.ask(program, |client| client.key_press().unwrap().unwrap())
}

/// bundled asks whether the person pressed the button of `log.open` of the app
/// `id` in a window of `process`, by `serial`: whether it ran.
fn runs(world: &mut World, process: u64, serial: u32, id: &str) -> bool {
    runs_at(world, (process, serial), id, monotonic_ns())
}

fn runs_at(world: &mut World, (process, serial): (u64, u32), id: &str, now_ns: u64) -> bool {
    let command = "log.open".to_owned();
    says(world, Asked::Press { number: 7, process, serial, id: id.to_owned(), command }, now_ns)
}

/// bundled asks `asked` at `now_ns`: what it is answered.
fn says(world: &mut World, asked: Asked, now_ns: u64) -> bool {
    world.desktop.permissions().hear(asked);
    world.desktop.press_buttons(now_ns);
    let said = world.desktop.permissions().take_says();
    world.settle();
    match said[..] {
        [Ask::Ran { number: 7, ran }] => ran,
        _ => panic!("{said:?}"),
    }
}

fn told(world: &mut World, (program, shortcuts): &(Program, GlobalShortcuts)) -> Vec<Told> {
    world.settle();
    world.ask(program, |client| client.caught_up().unwrap());
    shortcuts.told()
}

fn run() -> Told {
    Told::Run("log.open".to_owned())
}

/// What sessiond is asked to start.
fn starts(world: &mut World) -> Vec<String> {
    let says = world.desktop.take_says().into_iter();
    says.filter_map(|says| match says {
        Says::App { id, opens: Opens::InFront, .. } => Some(id),
        _ => None,
    })
    .collect()
}

#[test]
fn a_button_with_no_press_or_an_old_or_another_programs_runs_nothing() {
    let (mut world, settings) = with_settings();
    let water = hears(&mut world, WATER, RUNS);
    assert!(!runs(&mut world, SETTINGS, 0, WATER), "the person did nothing yet");
    let serial = press(&mut world, &settings);
    assert!(!runs(&mut world, OTHER, serial, WATER), "a program with no window");
    assert!(!runs(&mut world, RUNS, serial, WATER), "the app presses its own");
    assert!(!runs(&mut world, SETTINGS, serial + 1000, WATER), "made up");
    let later = monotonic_ns() + 2 * SECOND;
    assert!(!runs_at(&mut world, (SETTINGS, serial), WATER, later), "an old one");
    assert_eq!(told(&mut world, &water), []);
    assert_eq!(starts(&mut world), Vec::<String>::new());
    assert!(runs(&mut world, SETTINGS, serial, WATER), "none of these spent it");
    assert_eq!(told(&mut world, &water), [run()]);
}

#[test]
fn what_settings_does_itself_takes_a_press_of_its_own_too_and_no_app_hears_of_it() {
    let (mut world, settings) = with_settings();
    let water = hears(&mut world, WATER, RUNS);
    let did = |world: &mut World, process, serial, now_ns| {
        says(world, Asked::Did { number: 7, process, serial }, now_ns)
    };
    let now = monotonic_ns;
    assert!(!did(&mut world, SETTINGS, 0, now()), "the person did nothing yet");
    let serial = press(&mut world, &settings);
    assert!(!did(&mut world, OTHER, serial, now()), "another program's");
    assert!(!did(&mut world, SETTINGS, serial, now() + 2 * SECOND), "an old one");
    world.desktop.lock(true, now());
    assert!(!did(&mut world, SETTINGS, serial, now()), "the session is locked");
    world.desktop.lock(false, now());
    world.settle();
    let serial = press(&mut world, &settings);
    assert!(did(&mut world, SETTINGS, serial, now()));
    assert!(!did(&mut world, SETTINGS, serial, now()), "one press is for one act");
    assert!(!runs(&mut world, SETTINGS, serial, WATER), "nor for a button after it");
    assert_eq!(told(&mut world, &water), []);
    assert_eq!(starts(&mut world), Vec::<String>::new());
}

#[cfg(feature = "test-input")]
#[test]
fn no_program_that_drives_the_desktop_gives_a_permission_back_in_settings() {
    use super::screen_pictures::drives_keys;

    let (mut world, settings) = with_settings();
    let tester = super::test_input::start(&mut world);
    let did = |world: &mut World, serial| {
        says(world, Asked::Did { number: 7, process: SETTINGS, serial }, monotonic_ns())
    };
    drives_keys(&mut world, &tester, &[KEY_A]);
    let driven = world.ask(&settings, |client| client.key_press().unwrap().unwrap());
    assert!(!did(&mut world, driven));
    // The person's own key right after it is one.
    let theirs = press(&mut world, &settings);
    assert!(did(&mut world, theirs));
}

#[test]
fn a_thousand_askings_for_one_press_run_the_command_once() {
    let (mut world, settings) = with_settings();
    let water = hears(&mut world, WATER, RUNS);
    let serial = press(&mut world, &settings);
    let ran = (0..1000).filter(|_| runs(&mut world, SETTINGS, serial, WATER)).count();
    assert_eq!(ran, 1);
    assert_eq!(told(&mut world, &water), [run()]);
}

#[test]
fn nothing_runs_while_the_session_is_locked_or_another_window_lies_over_the_button() {
    let (mut world, settings) = with_settings();
    let water = hears(&mut world, WATER, RUNS);
    let serial = press(&mut world, &settings);
    world.desktop.lock(true, monotonic_ns());
    world.settle();
    assert!(!runs(&mut world, SETTINGS, serial, WATER));
    world.desktop.lock(false, monotonic_ns());
    world.settle();
    // The app itself says "Press Space to go on" over Settings.
    let over = program(&mut world, RUNS + 1, app(WATER));
    world.show(&over, (320, 200), 8);
    world.ask(&over, |client| client.hint(|object| object.set_above(true)).unwrap());
    world.settle();
    let front = world.desktop.shell().windows.stacked().last().unwrap().window.clone();
    world.desktop.shell_mut().go_to(&front);
    world.settle();
    let serial = press(&mut world, &settings);
    assert!(!runs(&mut world, SETTINGS, serial, WATER));
    assert_eq!(told(&mut world, &water), []);
}

#[test]
fn a_command_goes_to_its_own_app_whose_window_comes_in_front() {
    let mut world = World::one_screen();
    let water = hears(&mut world, WATER, RUNS);
    shows(&mut world, &water.0, "Water");
    let notes = hears(&mut world, NOTES, RUNS + 1);
    shows(&mut world, &notes.0, "Notes");
    let settings = program(&mut world, SETTINGS, Kind::Own);
    shows(&mut world, &settings, "Settings");
    waits();
    let serial = press(&mut world, &settings);
    assert!(runs(&mut world, SETTINGS, serial, WATER));
    assert_eq!(told(&mut world, &water), [run()]);
    assert_eq!(told(&mut world, &notes), []);
    assert_eq!(starts(&mut world), Vec::<String>::new());
    let front = world.desktop.shell().active().unwrap().clone();
    let process = |window: &smithay::desktop::Window| {
        use smithay::reexports::wayland_server::Resource;
        use smithay::wayland::seat::WaylandFocus;
        let client = window.wl_surface().unwrap().client().unwrap();
        crate::clients::Peer::of(&client).who.process
    };
    assert_eq!(process(&front), RUNS);
}

#[test]
fn an_app_that_does_not_run_is_started_and_hears_of_the_command_once() {
    let (mut world, settings) = with_settings();
    let serial = press(&mut world, &settings);
    assert!(runs(&mut world, SETTINGS, serial, WATER));
    assert_eq!(starts(&mut world), [WATER]);
    // Pressed again while it starts, it is one press.
    let serial = press(&mut world, &settings);
    assert!(runs(&mut world, SETTINGS, serial, WATER));
    assert_eq!(starts(&mut world), Vec::<String>::new());
    // Another app that starts meanwhile hears of nothing.
    let notes = hears(&mut world, NOTES, RUNS + 1);
    assert_eq!(told(&mut world, &notes), []);
    let water = hears(&mut world, WATER, RUNS);
    assert_eq!(told(&mut world, &water), [run()]);
    let again = hears(&mut world, WATER, RUNS + 2);
    assert_eq!(told(&mut world, &again), []);
}
