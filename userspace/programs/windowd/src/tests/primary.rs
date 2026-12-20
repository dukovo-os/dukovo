// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The primary selection (ADR 1092): what a window selects, which a
//! middle click pastes in another, only while the person has middle-click
//! paste on, and under the clipboard's rule: content only to the window
//! with the keyboard, within a second of that window's own input.

use std::time::Duration;

use input::abi::{BTN_LEFT, KEY_LEFTSHIFT};
use window_test::{Heard, KINDS};

use super::clipboard::{app, serves};
use super::{PATIENCE, Program, World, middle};
use crate::clients::Kind;
use crate::clipboard::input::PASTE_WINDOW;
use crate::settings::{Looks, Settings};

/// What a program is told of a primary selection that holds a text.
fn text() -> Option<Vec<String>> {
    Some(KINDS.map(str::to_owned).to_vec())
}

impl World {
    /// Has the desktop as the person set it: nothing fades, and
    /// middle-click paste is `on` or off.
    pub(super) fn middle_click_paste(&mut self, on: bool) {
        let look = Looks { still: true, ..Looks::default() };
        self.desktop
            .set(&Settings { look, middle_click_paste: on, ..Settings::default() })
            .unwrap();
    }

    /// Starts a program that is `kind` to the desktop, shows its window,
    /// which has the keyboard then, and has the program told of what is
    /// selected.
    pub(super) fn selecting_window(&mut self, kind: Kind, seed: u32) -> Program {
        let program = self.window_of(kind, seed);
        self.ask(&program, |client| client.use_primary_selection().unwrap());
        program
    }

    /// What `program` is next told is selected.
    pub(super) fn selection_told(&mut self, program: &Program) -> Option<Vec<String>> {
        self.ask(program, |client| {
            let told = |heard: &Heard| match heard {
                Heard::Primary(kinds) => Some(kinds.clone()),
                _ => None,
            };
            client.wait(PATIENCE, told).unwrap()
        })
    }

    /// Whether `program` hears that what it selected is dropped.
    fn selection_is_over(&mut self, program: &Program) {
        self.ask(program, |client| {
            client.wait(PATIENCE, |heard| (*heard == Heard::PrimaryOver).then_some(())).unwrap();
        });
    }

    /// Has `program` select `text`, after the person pressed a key in
    /// its window, which the selection answers.
    fn selects(&mut self, program: &Program, text: &'static str) {
        self.types_into(program);
        self.ask(program, move |client| client.select_primary(text).unwrap());
    }

    /// Waits until `program` hears `heard`.
    fn hears(&mut self, program: &Program, heard: Heard) {
        self.ask(program, move |client| {
            client.wait(PATIENCE, |told| (*told == heard).then_some(())).unwrap();
        });
    }

    /// What `program` pastes with no input of the person's before.
    fn pastes_selection_as_is(&mut self, program: &Program) -> Option<String> {
        self.ask(program, |client| client.paste_primary(PATIENCE).unwrap())
    }

    /// What `into` pastes of what `from`, another program, selected,
    /// after the person pressed a key in `into`'s window.
    fn pastes_selection(&mut self, from: &Program, into: &Program) -> Option<String> {
        serves(from);
        self.pastes_own_selection(into)
    }

    /// What `program` pastes of its own selection, which it writes
    /// itself while it waits, after the person pressed a key in its
    /// window.
    pub(super) fn pastes_own_selection(&mut self, program: &Program) -> Option<String> {
        self.types_into(program);
        self.pastes_selection_as_is(program)
    }
}

/// A desktop with middle-click paste on and a window that has the
/// keyboard and has selected a text.
fn front_with_selection() -> (World, Program) {
    let mut world = World::one_screen();
    world.middle_click_paste(true);
    let front = world.selecting_window(Kind::Own, 7);
    assert_eq!(world.selection_told(&front), None);
    world.selects(&front, "tea at four");
    assert_eq!(world.selection_told(&front), text());
    (world, front)
}

#[test]
fn nothing_is_selected_for_any_program_unless_the_person_turns_middle_click_paste_on() {
    let mut world = World::one_screen();
    let front = world.selecting_window(Kind::Own, 7);
    assert_eq!(world.selection_told(&front), None);
    // The selection is canceled as it is made, and nothing is held for
    // the window to paste.
    world.selects(&front, "tea at four");
    world.selection_is_over(&front);
    assert_eq!(world.pastes_selection_as_is(&front), None);
    // A program that comes while it is off is told that nothing is
    // selected too.
    let second = world.selecting_window(Kind::Own, 8);
    assert_eq!(world.selection_told(&second), None);
}

#[test]
fn what_one_window_selects_another_pastes() {
    let (mut world, first) = front_with_selection();
    // The second is told as it gets the keyboard, and pastes what the
    // first keeps.
    let second = world.selecting_window(app(false), 8);
    assert_eq!(world.selection_told(&second), text());
    assert_eq!(world.pastes_selection(&first, &second).as_deref(), Some("tea at four"));
    // A program pastes its own selection as any other's.
    world.selects(&second, "and cake");
    world.selection_is_over(&first);
    assert_eq!(world.selection_told(&second), text());
    assert_eq!(world.pastes_own_selection(&second).as_deref(), Some("and cake"));
    // Back in front, the first is told anew.
    world.switch();
    assert_eq!(world.selection_told(&first), text());
    assert_eq!(world.pastes_selection(&second, &first).as_deref(), Some("and cake"));
}

#[test]
fn selecting_does_not_touch_the_clipboard() {
    let (mut world, front) = front_with_selection();
    assert_eq!(world.ask(&front, |client| client.paste(PATIENCE).unwrap()), None);
}

#[test]
fn a_selection_is_taken_only_with_the_serial_of_an_event_the_program_was_sent_in_the_last_second() {
    let mut world = World::one_screen();
    world.middle_click_paste(true);
    let front = world.selecting_window(Kind::Own, 7);
    assert_eq!(world.selection_told(&front), None);
    // A serial that no event had.
    world.types_into(&front);
    world.ask(&front, |client| client.select_primary_answering("wrong", u32::MAX).unwrap());
    world.selection_is_over(&front);
    assert_eq!(world.pastes_own_selection(&front), None);
    // The serial of an event, too late.
    world.types_into(&front);
    let late = world.ask(&front, |client| client.input_serial().unwrap());
    std::thread::sleep(PASTE_WINDOW + Duration::from_millis(100));
    world.ask(&front, move |client| client.select_primary_answering("late", late).unwrap());
    world.selection_is_over(&front);
    // And still too late though the person pressed a key in the window
    // since.
    world.key(KEY_LEFTSHIFT, true);
    world.hears(&front, Heard::Key { code: KEY_LEFTSHIFT.into(), pressed: true });
    world.ask(&front, move |client| client.select_primary_answering("late", late).unwrap());
    world.selection_is_over(&front);
    world.key(KEY_LEFTSHIFT, false);
    assert_eq!(world.pastes_own_selection(&front), None);
    // No input at all: the program was sent no event with a serial.
    let other = world.selecting_window(Kind::Own, 8);
    assert_eq!(world.selection_told(&other), None);
    world.ask(&other, |client| client.select_primary("none").unwrap());
    world.selection_is_over(&other);
    // With the serial of the key it was sent, a selection is taken.
    world.selects(&other, "in time");
    assert_eq!(world.selection_told(&other), text());
    assert_eq!(world.pastes_own_selection(&other).as_deref(), Some("in time"));
}

#[test]
fn a_selection_made_by_a_drag_longer_than_a_second_is_taken_with_the_serial_of_its_release() {
    let mut world = World::one_screen();
    world.middle_click_paste(true);
    let front = world.selecting_window(Kind::Own, 7);
    assert_eq!(world.selection_told(&front), None);
    let (left, top) = middle((320, 200));
    world.point(left as i32 + 40, top as i32 + 40);
    world.button(BTN_LEFT, true);
    world.hears(&front, Heard::Button { code: BTN_LEFT.into(), pressed: true });
    std::thread::sleep(PASTE_WINDOW + Duration::from_millis(500));
    world.point(left as i32 + 120, top as i32 + 40);
    world.button(BTN_LEFT, false);
    world.hears(&front, Heard::Button { code: BTN_LEFT.into(), pressed: false });
    // The press is long past; the release is a moment ago.
    world.ask(&front, |client| client.select_primary("dragged over").unwrap());
    assert_eq!(world.selection_told(&front), text());
    assert_eq!(world.pastes_own_selection(&front).as_deref(), Some("dragged over"));
}

#[test]
fn a_program_in_the_back_selects_nothing_even_with_the_serial_of_its_own_input() {
    let mut world = World::one_screen();
    world.middle_click_paste(true);
    let behind = world.selecting_window(Kind::Own, 7);
    let front = world.selecting_window(Kind::Own, 8);
    assert_eq!(world.selection_told(&behind), None);
    assert_eq!(world.selection_told(&front), None);
    // The window in the back is told as it gets the keyboard and takes
    // the person's key, then loses the keyboard again.
    world.switch();
    world.types_into(&behind);
    world.switch();
    world.ask(&behind, |client| client.select_primary("from the back").unwrap());
    world.selection_is_over(&behind);
    assert_eq!(world.selection_told(&front), None);
    assert_eq!(world.pastes_own_selection(&front), None);
}

#[test]
fn a_paste_is_served_in_the_second_after_the_window_s_own_input_and_not_later() {
    let (mut world, front) = front_with_selection();
    world.types_into(&front);
    assert_eq!(world.pastes_selection_as_is(&front).as_deref(), Some("tea at four"));
    // The descriptor is closed with nothing written: what the program
    // reads is empty.
    world.types_into(&front);
    std::thread::sleep(PASTE_WINDOW + Duration::from_millis(100));
    assert_eq!(world.pastes_selection_as_is(&front).as_deref(), Some(""));
}

#[test]
fn a_paste_with_no_input_to_the_window_is_closed_unwritten() {
    let mut world = World::one_screen();
    world.middle_click_paste(true);
    let first = world.selecting_window(Kind::Own, 7);
    assert_eq!(world.selection_told(&first), None);
    world.selects(&first, "tea at four");
    assert_eq!(world.selection_told(&first), text());
    // The second window got the keyboard and was sent no key.
    let second = world.selecting_window(Kind::Own, 8);
    assert_eq!(world.selection_told(&second), text());
    assert_eq!(world.pastes_selection_as_is(&second).as_deref(), Some(""));
}

#[test]
fn a_window_without_the_keyboard_is_not_served_even_with_input() {
    let mut world = World::one_screen();
    world.middle_click_paste(true);
    let back = world.selecting_window(Kind::Own, 7);
    let front = world.selecting_window(Kind::Own, 8);
    assert_eq!(world.selection_told(&back), None);
    assert_eq!(world.selection_told(&front), None);
    world.selects(&front, "tea at four");
    assert_eq!(world.selection_told(&front), text());
    // The window in the back is told as it gets the keyboard, takes the
    // person's key, and loses the keyboard again.
    world.switch();
    assert_eq!(world.selection_told(&back), text());
    world.types_into(&back);
    world.switch();
    assert_eq!(world.pastes_selection_as_is(&back).as_deref(), Some(""));
    // The window that has the keyboard is served as ever.
    assert_eq!(world.selection_told(&front), text());
    assert_eq!(world.pastes_own_selection(&front).as_deref(), Some("tea at four"));
}

#[test]
fn what_an_elevated_program_selects_is_an_elevated_program_s_alone() {
    let (mut world, own) = front_with_selection();
    let elevated = world.selecting_window(Kind::Elevated, 8);
    // An elevated program reads the person's selection.
    assert_eq!(world.selection_told(&elevated), text());
    assert_eq!(world.pastes_selection(&own, &elevated).as_deref(), Some("tea at four"));
    // Not held to the person's input, it selects at once.
    world.ask(&elevated, |client| client.select_primary("root's").unwrap());
    world.selection_is_over(&own);
    assert_eq!(world.selection_told(&elevated), text());
    assert_eq!(world.pastes_selection_as_is(&elevated).as_deref(), Some("root's"));
    // The person's program is told that nothing is selected when it gets
    // the keyboard back: it pastes neither root's text nor what was
    // there before it.
    world.switch();
    assert_eq!(world.selection_told(&own), None);
    assert_eq!(world.pastes_own_selection(&own), None);
}

#[test]
fn turning_middle_click_paste_off_drops_the_selection_and_it_stays_dropped() {
    let (mut world, front) = front_with_selection();
    world.middle_click_paste(false);
    world.selection_is_over(&front);
    assert_eq!(world.selection_told(&front), None);
    assert_eq!(world.pastes_own_selection(&front), None);
    // Turned on again, nothing is selected until a program selects.
    world.middle_click_paste(true);
    assert_eq!(world.pastes_own_selection(&front), None);
    world.selects(&front, "again");
    assert_eq!(world.selection_told(&front), text());
    assert_eq!(world.pastes_own_selection(&front).as_deref(), Some("again"));
}

#[test]
fn the_selection_is_dropped_once_the_program_that_made_it_is_gone() {
    let (mut world, stays) = front_with_selection();
    let goes = world.selecting_window(Kind::Own, 8);
    assert_eq!(world.selection_told(&goes), text());
    world.selects(&goes, "gone with it");
    world.selection_is_over(&stays);
    assert_eq!(world.selection_told(&goes), text());
    drop(goes);
    // The program that has the keyboard now is told that nothing is
    // selected.
    assert_eq!(world.selection_told(&stays), None);
    assert_eq!(world.pastes_own_selection(&stays), None);
}
