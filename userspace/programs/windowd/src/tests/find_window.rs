// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window a process shows itself in (`dukovo_find_window_v1`): who is
//! offered it, which window it is, and what brings it forward.

use input::abi::KEY_A;
use window_protocols::accessibility::Action;

use super::desktopd::shows;
use super::typed::program;
use super::who::app;
use super::{Program, World, middle};
use crate::clients::Kind;

/// The process of the program that asks, and that of a terminal.
const FILES: u64 = 20;
const TERMINAL: u64 = 0x1_0000_0028;
/// The shell in the terminal, and the command it runs, which holds the file.
const SHELL: u64 = 41;
const COMMAND: u64 = 0x2_0000_002a;
/// A process with a window of its own that a command in the terminal
/// started.
const VIEWER: u64 = 43;
/// The first of a line of processes, each the parent of the one before,
/// which ends in the terminal; each number is one more.
const DEEP: u64 = 1_000;

/// The processes of the tests: which one is above another.
fn above(process: u64) -> Option<u64> {
    match process {
        COMMAND | VIEWER => Some(SHELL),
        SHELL => Some(TERMINAL),
        // A process that is its own parent, which no kernel has.
        9 => Some(9),
        DEEP..2_000 => Some(process + 1),
        2_000 => Some(TERMINAL),
        FILES | TERMINAL => Some(1),
        _ => None,
    }
}

/// A desktop with the window of a terminal and, in front with the
/// keyboard, that of the program that asks.
fn with_terminal() -> (World, Program, Program) {
    let mut world = World::one_screen();
    world.desktop.window_finder().above(above);
    let terminal = program(&mut world, TERMINAL, Kind::Own);
    shows(&mut world, &terminal, "Terminal");
    let files = program(&mut world, FILES, Kind::Own);
    shows(&mut world, &files, "Files");
    (world, terminal, files)
}

/// Whether each of `processes` has a window, as `asker` is answered.
fn found<const N: usize>(world: &mut World, asker: &Program, processes: [u64; N]) -> [bool; N] {
    let answers = world.ask(asker, move |client| client.have_windows(&processes).unwrap());
    assert!(answers.iter().map(|found| found.process).eq(processes), "answered in turn");
    std::array::from_fn(|at| answers[at].has)
}

/// Has `asker` show the window of `process`, by its last press of a key,
/// and gives the title of the window with the keyboard then.
fn show(world: &mut World, asker: &Program, process: u64) -> String {
    world.ask(asker, move |client| {
        let serial = client.key_press().unwrap().unwrap_or(0);
        client.show_window_of(process, serial).unwrap();
    });
    world.settle();
    world.desktop.active_title().unwrap()
}

/// Has the person press the window that opened second, the program's that
/// asks, where no other lies over it.
fn take_up_files(world: &mut World) {
    let (left, top) = middle((320, 200));
    world.click(left as i32 + 45, top as i32 + 220);
    world.settle();
    assert_eq!(world.desktop.active_title().unwrap(), "Files");
}

#[test]
fn the_person_s_own_programs_are_offered_it_and_no_app_and_no_program_of_root_s() {
    let mut world = World::one_screen();
    let cases = [(Kind::Own, true), (app("org.example.files"), false), (Kind::Elevated, false)];
    for (kind, offered) in cases {
        let program = world.program_as(kind.clone());
        let globals = world.ask(&program, |client| client.offered());
        assert_eq!(globals.iter().any(|name| name == "dukovo_find_window_v1"), offered, "{kind:?}");
    }
}

#[test]
fn a_process_has_the_window_of_the_nearest_one_above_it_that_has_one() {
    let (mut world, terminal, files) = with_terminal();
    let processes = [TERMINAL, SHELL, COMMAND, VIEWER, 1, 77, 9];
    let has = [true, true, true, true, false, false, false];
    assert_eq!(found(&mut world, &files, processes), has);
    // One without a window of its own is shown by its terminal, and one
    // with a window by that.
    world.tap(KEY_A);
    assert_eq!(show(&mut world, &files, VIEWER), "Terminal");
    let viewer = program(&mut world, VIEWER, app("org.example.viewer"));
    shows(&mut world, &viewer, "Picture");
    take_up_files(&mut world);
    world.tap(KEY_A);
    assert_eq!(show(&mut world, &files, VIEWER), "Picture");
    // The one above it is gone.
    terminal.ends(&mut world);
    assert_eq!(found(&mut world, &files, [VIEWER, COMMAND]), [true, false]);
}

#[test]
fn no_more_than_64_processes_are_looked_at() {
    let (mut world, _terminal, files) = with_terminal();
    // The terminal is the 64th from the first of these, and the 65th from
    // the second.
    assert_eq!(found(&mut world, &files, [2_000 - 62, 2_000 - 63]), [true, false]);
}

#[test]
fn a_window_of_the_program_that_asks_is_none_to_show() {
    let (mut world, terminal, files) = with_terminal();
    assert_eq!(found(&mut world, &files, [FILES, TERMINAL]), [false, true]);
    assert_eq!(found(&mut world, &terminal, [FILES, SHELL]), [true, false]);
}

#[test]
fn of_several_windows_the_one_used_last_is_shown() {
    let (mut world, _terminal, files) = with_terminal();
    let second = program(&mut world, TERMINAL, Kind::Own);
    shows(&mut world, &second, "Another terminal");
    world.tap(KEY_A);
    assert_eq!(show(&mut world, &second, FILES), "Files");
    world.tap(KEY_A);
    assert_eq!(show(&mut world, &files, COMMAND), "Another terminal");
}

#[test]
fn a_minimized_window_is_shown_again() {
    let (mut world, terminal, files) = with_terminal();
    world.ask(&terminal, |client| client.minimize().unwrap());
    world.settle();
    world.tap(KEY_A);
    assert_eq!(show(&mut world, &files, COMMAND), "Terminal");
}

#[test]
fn a_window_comes_forward_once_for_what_the_person_did_and_for_nothing_else() {
    let (mut world, terminal, files) = with_terminal();
    assert_eq!(show(&mut world, &files, COMMAND), "Files", "they did nothing");
    world.tap(KEY_A);
    // The press was the program's it went to.
    let pressed = world.ask(&files, |client| client.key_press().unwrap().unwrap());
    world.ask(&terminal, move |client| client.show_window_of(FILES, pressed).unwrap());
    assert_eq!(show(&mut world, &files, COMMAND), "Terminal");
    // It is spent: once they are back in the program, it shows nothing by
    // the same key.
    take_up_files(&mut world);
    assert_eq!(show(&mut world, &files, COMMAND), "Files");
}

#[test]
fn what_the_screen_reader_does_for_the_person_shows_a_window_too() {
    let (mut world, _terminal, files) = with_terminal();
    world.tap(KEY_A);
    assert_eq!(show(&mut world, &files, COMMAND), "Terminal");
    take_up_files(&mut world);
    world.ask(&files, |client| client.describe().unwrap());
    let reader = world.reads();
    world.reader_told(&reader);
    // It presses the button in the window that opened second, which has no
    // event: the program names the key before, which is spent.
    world.reader_asks(&reader, |reader| reader.act(2, 2, Action::Press));
    assert_eq!(show(&mut world, &files, COMMAND), "Terminal");
    take_up_files(&mut world);
    assert_eq!(show(&mut world, &files, COMMAND), "Files", "its act is spent as well");
}
