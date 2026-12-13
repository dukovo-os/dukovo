// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A hidden window is hinted that it will likely be shown
//! (`dukovo_frame_clock_v1`'s `about_to_show` and `show_canceled`,
//! dukovo-frame-clock(7)): by the list of windows, once its selection
//! rests, and by the press of a frame's minimize or close button, and
//! told when the show will not come. A program of version 1 hears none
//! of it.

use input::abi::{BTN_LEFT, KEY_ESC, KEY_LEFTALT, KEY_TAB};
use window_frame::{Button, Shape};
use window_test::Paced;

use super::managed::{frame_of, on};
use super::{Program, World};

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

/// The size of the own pixels of a maximized window on a screen of
/// 1024 by 768.
const FILLS: (u32, u32) = (1024, 732);

/// A step of the time a test lets pass at a time, which a hint timer
/// is not longer than.
const STEP_NS: u64 = 100_000_000;

impl World {
    /// A program that speaks version 6 of xdg-shell, with its window
    /// shown and a frame clock of the manager's `version`.
    fn clocked(&mut self, seed: u32, version: u32) -> Program {
        let program = self.program();
        self.ask(&program, |client| client.speak_xdg_shell_of(6).unwrap());
        self.show(&program, SIZE, seed);
        self.ask(&program, move |client| client.hear_frame_clock_of_version(version).unwrap());
        program
    }

    /// Three windows of version 2 clocks, the last in front: the first
    /// two are minimized, so they are suspended, the one shown last
    /// of them after the other.
    fn hidden_pair(&mut self) -> [Program; 3] {
        let first = self.clocked(5, 2);
        let second = self.clocked(6, 2);
        self.ask(&first, |client| client.minimize().unwrap());
        self.ask(&second, |client| client.minimize().unwrap());
        let front = self.clocked(7, 2);
        self.settle();
        [first, second, front]
    }

    /// Lets `ns` nanoseconds pass, a step at a time, for the desktop to
    /// do what is due in each.
    fn rest_for(&mut self, ns: u64) {
        let mut passed = 0;
        while passed < ns {
            self.kernel.borrow_mut().pass(STEP_NS);
            self.turn();
            passed += STEP_NS;
        }
    }

    /// What `program` heard of its window's frame clock.
    fn clock_of(&mut self, program: &Program) -> Paced {
        self.ask(program, |client| client.frame_clock_said().unwrap())
    }

    /// How many hints and cancellations `program` heard.
    fn hints_of(&mut self, program: &Program) -> (u32, u32) {
        let paced = self.clock_of(program);
        (paced.hinted, paced.canceled)
    }
}

#[test]
fn the_list_s_first_selection_is_hinted_at_the_tab_press_and_the_next_after_a_rest() {
    let mut world = World::one_screen();
    let [first, second, _front] = world.hidden_pair();
    assert_eq!(world.hints_of(&first), (0, 0));
    world.key(KEY_LEFTALT, true);
    world.tap(KEY_TAB);
    // The window used before the one in front, at once.
    assert_eq!(world.hints_of(&second), (1, 0));
    world.tap(KEY_TAB);
    // The selection reached the next, which is hinted once it has
    // rested; the first is told at once that no show comes.
    assert_eq!(world.hints_of(&second), (1, 1));
    world.rest_for(STEP_NS);
    assert_eq!(world.hints_of(&first), (0, 0));
    world.rest_for(2 * STEP_NS);
    assert_eq!(world.hints_of(&first), (1, 0));
}

#[test]
fn a_selection_that_rests_is_hinted_again_each_second() {
    let mut world = World::one_screen();
    let [_first, second, _front] = world.hidden_pair();
    world.key(KEY_LEFTALT, true);
    world.tap(KEY_TAB);
    world.rest_for(2_500_000_000);
    assert_eq!(world.hints_of(&second), (3, 0));
}

#[test]
fn a_list_closed_on_a_window_cancels_the_windows_it_left_and_not_that_one() {
    let mut world = World::one_screen();
    let [first, second, _front] = world.hidden_pair();
    world.key(KEY_LEFTALT, true);
    world.tap(KEY_TAB);
    world.tap(KEY_TAB);
    world.rest_for(3 * STEP_NS);
    assert_eq!(world.hints_of(&first), (1, 0));
    world.key(KEY_LEFTALT, false);
    world.settle();
    assert_eq!(world.hints_of(&first), (1, 0));
    assert_eq!(world.hints_of(&second), (1, 1));
}

#[test]
fn escape_cancels_the_hint_of_the_selection() {
    let mut world = World::one_screen();
    let [first, second, _front] = world.hidden_pair();
    world.key(KEY_LEFTALT, true);
    world.tap(KEY_TAB);
    world.tap(KEY_TAB);
    world.rest_for(3 * STEP_NS);
    world.tap(KEY_ESC);
    world.key(KEY_LEFTALT, false);
    world.settle();
    assert_eq!(world.hints_of(&first), (1, 1));
    assert_eq!(world.hints_of(&second), (1, 1));
    // The list is closed: nothing is hinted again.
    world.rest_for(2_000_000_000);
    assert_eq!(world.hints_of(&first), (1, 1));
}

#[test]
fn a_click_beside_the_list_cancels_the_hint_of_the_selection() {
    let mut world = World::one_screen();
    let [_first, second, _front] = world.hidden_pair();
    world.key(KEY_LEFTALT, true);
    world.tap(KEY_TAB);
    assert_eq!(world.hints_of(&second), (1, 0));
    world.click(2, 2);
    assert_eq!(world.hints_of(&second), (1, 1));
}

#[test]
fn a_window_that_is_not_suspended_is_never_hinted() {
    let mut world = World::one_screen();
    let one = world.clocked(5, 2);
    let two = world.clocked(6, 2);
    let _front = world.clocked(7, 2);
    world.settle();
    world.key(KEY_LEFTALT, true);
    world.tap(KEY_TAB);
    world.rest_for(1_500_000_000);
    world.tap(KEY_TAB);
    world.rest_for(1_500_000_000);
    assert_eq!(world.hints_of(&one), (0, 0));
    assert_eq!(world.hints_of(&two), (0, 0));
}

/// A window of a clock of version 2 that a maximized one covers, and
/// the one that covers it.
fn covered(world: &mut World) -> (Program, Program) {
    let behind = world.clocked(5, 2);
    let front = world.clocked(6, 2);
    world.ask(&front, |client| client.maximize(true).unwrap());
    let (_, maximized) = world.follow(&front, SIZE, 7);
    assert!(maximized);
    world.settle();
    (behind, front)
}

#[test]
fn the_press_of_a_minimize_button_hints_what_it_uncovers_and_a_release_beside_it_cancels() {
    let mut world = World::one_screen();
    let (behind, _front) = covered(&mut world);
    let minimize = on(&frame_of(FILLS, Shape::Maximized), Button::Minimize);
    world.point(minimize.0, minimize.1);
    world.button(BTN_LEFT, true);
    assert_eq!(world.hints_of(&behind), (1, 0));
    world.point(minimize.0, 400);
    world.button(BTN_LEFT, false);
    assert_eq!(world.hints_of(&behind), (1, 1));
}

#[test]
fn a_held_button_whose_window_goes_cancels_what_its_press_hinted() {
    let mut world = World::one_screen();
    let (behind, front) = covered(&mut world);
    let minimize = on(&frame_of(FILLS, Shape::Maximized), Button::Minimize);
    world.point(minimize.0, minimize.1);
    world.button(BTN_LEFT, true);
    assert_eq!(world.hints_of(&behind), (1, 0));
    world.ask(&front, |client| client.close_window().unwrap());
    world.settle();
    assert_eq!(world.hints_of(&behind), (1, 1));
    // The release that comes after tells nothing more.
    world.button(BTN_LEFT, false);
    world.settle();
    assert_eq!(world.hints_of(&behind), (1, 1));
}

#[test]
fn a_click_on_a_close_button_hints_what_it_uncovers_and_cancels_nothing() {
    let mut world = World::one_screen();
    let (behind, _front) = covered(&mut world);
    let close = on(&frame_of(FILLS, Shape::Maximized), Button::Close);
    world.point(close.0, close.1);
    world.button(BTN_LEFT, true);
    assert_eq!(world.hints_of(&behind), (1, 0));
    world.button(BTN_LEFT, false);
    world.settle();
    assert_eq!(world.hints_of(&behind), (1, 0));
}

#[test]
fn the_press_of_a_maximize_button_hints_nothing() {
    let mut world = World::one_screen();
    let (behind, _front) = covered(&mut world);
    let maximize = on(&frame_of(FILLS, Shape::Maximized), Button::Maximize);
    world.point(maximize.0, maximize.1);
    world.button(BTN_LEFT, true);
    assert_eq!(world.hints_of(&behind), (0, 0));
    world.button(BTN_LEFT, false);
}

#[test]
fn a_program_of_version_1_hears_no_hint_and_no_screen_size() {
    let mut world = World::one_screen();
    let first = world.clocked(5, 1);
    let second = world.clocked(6, 1);
    let _front = world.clocked(7, 2);
    world.ask(&first, |client| client.minimize().unwrap());
    world.ask(&second, |client| client.minimize().unwrap());
    world.settle();
    world.key(KEY_LEFTALT, true);
    world.tap(KEY_TAB);
    world.tap(KEY_TAB);
    world.rest_for(3 * STEP_NS);
    world.tap(KEY_ESC);
    world.key(KEY_LEFTALT, false);
    world.settle();
    for program in [&first, &second] {
        let paced = world.clock_of(program);
        assert_eq!((paced.hinted, paced.canceled, paced.size), (0, 0, None));
        assert!(paced.timing.is_some());
    }
}

#[test]
fn the_screen_size_comes_with_the_first_batch() {
    let mut world = World::one_screen();
    let program = world.clocked(5, 2);
    world.settle();
    let paced = world.clock_of(&program);
    assert_eq!(paced.size, Some((1024, 768)));
    assert_eq!(paced.batches, 1);
}

#[test]
fn a_screen_turned_on_its_side_is_told_as_turned() {
    let mut world = World::one_screen();
    let program = world.clocked(5, 2);
    world.settle();
    super::screens::set(&mut world, r#"{"screens": {"virtio0/0": {"turn": 90}}}"#);
    assert_eq!(world.clock_of(&program).size, Some((768, 1024)));
}
