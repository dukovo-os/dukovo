// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clipboard (ADR 0844): what one program copied another pastes,
//! told to the program with the keyboard and to the programs that
//! watch, and what an elevated program copied to elevated programs
//! alone (ADR 0843).

use std::sync::Arc;
use std::time::Duration;

use input::abi::{KEY_A, KEY_LEFTALT, KEY_TAB};
use window_test::{Heard, KINDS};

use super::{PATIENCE, Program, World};
use crate::clients::{App, Kind};
use crate::clipboard::input::PASTE_WINDOW;

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

/// A program of a bundle, which the person gave `clipboard.read` or
/// did not.
pub(super) fn app(reads_clipboard: bool) -> Kind {
    Kind::App(Arc::new(App { id: "org.example.notes".to_owned(), reads_clipboard, quiet: false }))
}

/// What a program is told of a clipboard that holds a text.
fn text() -> Option<Vec<String>> {
    Some(KINDS.map(str::to_owned).to_vec())
}

/// Has `from`, which copied, write its text for the next program that
/// pastes it, without waiting for that.
pub(super) fn serves(from: &Program) {
    from.jobs.send(Box::new(|client| client.serve(PATIENCE).unwrap())).unwrap();
}

impl World {
    /// Starts a program that is `kind` to the desktop and shows its
    /// window, which has the keyboard then; the program is told of the
    /// clipboard from then on.
    pub(super) fn window_of(&mut self, kind: Kind, seed: u32) -> Program {
        let program = self.program_as(kind);
        self.show(&program, SIZE, seed);
        self.ask(&program, |client| client.use_clipboard().unwrap());
        program
    }

    /// What `program` is next told the clipboard holds, as the program
    /// with the keyboard.
    fn clipboard_told(&mut self, program: &Program) -> Option<Vec<String>> {
        self.ask(program, |client| {
            let told = |heard: &Heard| match heard {
                Heard::Clipboard(kinds) => Some(kinds.clone()),
                _ => None,
            };
            client.wait(PATIENCE, told).unwrap()
        })
    }

    /// As [`World::clipboard_told`], as a program that watches.
    fn watcher_told(&mut self, program: &Program) -> Option<Vec<String>> {
        self.ask(program, |client| {
            let told = |heard: &Heard| match heard {
                Heard::Watched(kinds) => Some(kinds.clone()),
                _ => None,
            };
            client.wait(PATIENCE, told).unwrap()
        })
    }

    /// What `into` pastes, which `from`, another program, copied, after
    /// the person pressed a key in `into`'s window.
    fn pastes(&mut self, from: &Program, into: &Program) -> Option<String> {
        serves(from);
        self.pastes_own(into)
    }

    /// What `program` pastes when the clipboard holds nothing for it,
    /// or its own copy, which it writes itself while it waits, after
    /// the person pressed a key in its window.
    fn pastes_own(&mut self, program: &Program) -> Option<String> {
        self.types_into(program);
        self.pastes_as_is(program)
    }

    /// What `program` pastes with no input of the person's before.
    pub(super) fn pastes_as_is(&mut self, program: &Program) -> Option<String> {
        self.ask(program, |client| client.paste(PATIENCE).unwrap())
    }

    /// Has `program` copy `text`, after the person pressed a key in its
    /// window, which the copy answers.
    fn copies(&mut self, program: &Program, text: &'static str) {
        self.types_into(program);
        self.ask(program, move |client| client.copy(text).unwrap());
    }

    /// Presses a key of the window with the keyboard, and waits until
    /// `program`, whose window it is, heard it: the serial of what it
    /// hears is what a copy answers to.
    pub(super) fn types_into(&mut self, program: &Program) {
        self.tap(KEY_A);
        self.ask(program, |client| {
            let typed = |heard: &Heard| matches!(heard, Heard::Key { pressed: false, .. });
            client.wait(PATIENCE, |heard| typed(heard).then_some(())).unwrap();
        });
    }

    /// Whether `program` hears that its copy is over.
    fn copy_is_over(&mut self, program: &Program) {
        self.ask(program, |client| {
            client.wait(PATIENCE, |heard| (*heard == Heard::CopyOver).then_some(())).unwrap();
        });
    }

    /// Gives the keyboard to the window used before the one that has
    /// it.
    pub(super) fn switch(&mut self) {
        self.chord(KEY_LEFTALT, KEY_TAB);
        self.settle();
    }
}

#[test]
fn what_one_window_copies_another_pastes() {
    let mut world = World::one_screen();
    let first = world.window_of(Kind::Own, 7);
    assert_eq!(world.clipboard_told(&first), None, "a new desktop's clipboard is empty");
    world.copies(&first, "tea at four");
    assert_eq!(world.clipboard_told(&first), text());
    // The second is told as it gets the keyboard, and pastes what the
    // first keeps.
    let second = world.window_of(app(false), 8);
    assert_eq!(world.clipboard_told(&second), text());
    assert_eq!(world.pastes(&first, &second).as_deref(), Some("tea at four"));
    // A program pastes its own copy as any other's.
    world.copies(&second, "and cake");
    world.copy_is_over(&first);
    assert_eq!(world.clipboard_told(&second), text());
    assert_eq!(world.pastes_own(&second).as_deref(), Some("and cake"));
    // Back in front, the first is told anew: what it was told before
    // held until it lost the keyboard.
    world.switch();
    assert_eq!(world.clipboard_told(&first), text());
    assert_eq!(world.pastes(&second, &first).as_deref(), Some("and cake"));
}

#[test]
fn copying_takes_the_keyboard() {
    let mut world = World::one_screen();
    let behind = world.window_of(Kind::Own, 7);
    assert_eq!(world.clipboard_told(&behind), None);
    let front = world.window_of(Kind::Own, 8);
    assert_eq!(world.clipboard_told(&front), None);
    world.ask(&behind, |client| client.copy("from the back").unwrap());
    world.copy_is_over(&behind);
    assert_eq!(world.pastes_own(&front), None);
    // The program in front copies as ever.
    world.copies(&front, "from the front");
    assert_eq!(world.clipboard_told(&front), text());
    assert_eq!(world.pastes_own(&front).as_deref(), Some("from the front"));
}

#[test]
fn what_an_elevated_program_copies_is_an_elevated_program_s_alone() {
    let mut world = World::one_screen();
    let own = world.window_of(Kind::Own, 7);
    assert_eq!(world.clipboard_told(&own), None);
    world.copies(&own, "the person's");
    assert_eq!(world.clipboard_told(&own), text());
    let watcher = world.program();
    world.ask(&watcher, |client| client.watch().unwrap());
    assert_eq!(world.watcher_told(&watcher), text());

    // An elevated program reads the person's copy, as root reads
    // anything of the person's.
    let elevated = world.window_of(Kind::Elevated, 8);
    assert_eq!(world.clipboard_told(&elevated), text());
    assert_eq!(world.pastes(&own, &elevated).as_deref(), Some("the person's"));
    world.ask(&elevated, |client| client.copy("root's").unwrap());
    world.copy_is_over(&own);
    assert_eq!(world.clipboard_told(&elevated), text());
    // The person's watcher is told that the clipboard is empty, and so
    // is the person's program when it has the keyboard again: neither
    // pastes root's text, nor what was there before it.
    assert_eq!(world.watcher_told(&watcher), None);
    assert_eq!(world.ask(&watcher, |client| client.paste_watched(PATIENCE).unwrap()), None);
    world.switch();
    assert_eq!(world.clipboard_told(&own), None);
    assert_eq!(world.pastes_own(&own), None);

    // Another elevated program is told, in front and as a watcher.
    let other = world.window_of(Kind::Elevated, 9);
    assert_eq!(world.clipboard_told(&other), text());
    assert_eq!(world.pastes(&elevated, &other).as_deref(), Some("root's"));
    world.ask(&other, |client| client.watch().unwrap());
    assert_eq!(world.watcher_told(&other), text());

    // The person's next copy is every program's again.
    world.switch();
    assert_eq!(world.clipboard_told(&own), None);
    world.copies(&own, "the person's again");
    world.copy_is_over(&elevated);
    assert_eq!(world.watcher_told(&watcher), text());
    assert_eq!(world.watcher_told(&other), text());
}

#[test]
fn a_program_that_watches_is_told_of_each_copy_and_may_copy_with_no_window() {
    let mut world = World::one_screen();
    let watcher = world.program();
    world.ask(&watcher, |client| client.watch().unwrap());
    assert_eq!(world.watcher_told(&watcher), None);
    let front = world.window_of(Kind::Own, 7);
    assert_eq!(world.clipboard_told(&front), None);
    world.copies(&front, "one");
    assert_eq!(world.watcher_told(&watcher), text());
    serves(&front);
    let pasted = world.ask(&watcher, |client| client.paste_watched(PATIENCE).unwrap());
    assert_eq!(pasted.as_deref(), Some("one"));
    // What the watcher copies, the window in front pastes.
    assert_eq!(world.clipboard_told(&front), text());
    world.ask(&watcher, |client| client.copy_watching("two").unwrap());
    world.copy_is_over(&front);
    assert_eq!(world.clipboard_told(&front), text());
    assert_eq!(world.watcher_told(&watcher), text());
    assert_eq!(world.pastes(&watcher, &front).as_deref(), Some("two"));
}

#[test]
fn an_app_watches_the_clipboard_only_with_the_person_s_leave() {
    let mut world = World::one_screen();
    for (kind, may) in
        [(Kind::Own, true), (Kind::Elevated, true), (app(true), true), (app(false), false)]
    {
        let program = world.program_as(kind.clone());
        assert_eq!(world.ask(&program, |client| client.may_watch()), may, "{kind:?}");
        let watches = world.ask(&program, window_test::Client::watch);
        assert_eq!(watches.is_ok(), may, "{kind:?}: {watches:?}");
    }
}

#[test]
fn the_clipboard_is_empty_once_the_program_that_copied_is_gone() {
    let mut world = World::one_screen();
    let stays = world.window_of(Kind::Own, 7);
    assert_eq!(world.clipboard_told(&stays), None);
    world.ask(&stays, |client| client.watch().unwrap());
    assert_eq!(world.watcher_told(&stays), None);
    let goes = world.window_of(Kind::Own, 8);
    assert_eq!(world.clipboard_told(&goes), None);
    world.copies(&goes, "gone with it");
    assert_eq!(world.watcher_told(&stays), text());
    drop(goes);
    // Told as a watcher, and as the program that has the keyboard now.
    assert_eq!(world.watcher_told(&stays), None);
    assert_eq!(world.clipboard_told(&stays), None);
    assert_eq!(world.pastes_own(&stays), None);
}

#[test]
fn a_drag_out_of_a_window_is_over_as_it_starts() {
    let mut world = World::one_screen();
    let program = world.window_of(Kind::Own, 7);
    assert_eq!(world.clipboard_told(&program), None);
    world.ask(&program, |client| client.drag("carried off").unwrap());
    world.copy_is_over(&program);
    // The clipboard holds nothing of it, and the program goes on.
    world.copies(&program, "copied instead");
    assert_eq!(world.clipboard_told(&program), text());
    assert_eq!(world.pastes_own(&program).as_deref(), Some("copied instead"));
}

/// A window that has the keyboard, with a text that a watcher copied
/// for it to paste: the watcher copies with no window and no input.
fn front_and_watcher(world: &mut World) -> (Program, Program) {
    let front = world.window_of(Kind::Own, 7);
    assert_eq!(world.clipboard_told(&front), None);
    let watcher = world.program();
    world.ask(&watcher, |client| client.watch().unwrap());
    assert_eq!(world.watcher_told(&watcher), None);
    world.ask(&watcher, |client| client.copy_watching("tea at four").unwrap());
    assert_eq!(world.clipboard_told(&front), text());
    (front, watcher)
}

#[test]
fn a_paste_is_served_in_the_second_after_the_window_s_own_input_and_not_later() {
    let mut world = World::one_screen();
    let (front, watcher) = front_and_watcher(&mut world);
    world.types_into(&front);
    serves(&watcher);
    assert_eq!(world.pastes_as_is(&front).as_deref(), Some("tea at four"));
    // The descriptor is closed with nothing written: what the program
    // reads is empty.
    world.types_into(&front);
    std::thread::sleep(PASTE_WINDOW + Duration::from_millis(100));
    assert_eq!(world.pastes_as_is(&front).as_deref(), Some(""));
}

#[test]
fn a_paste_with_no_input_to_the_window_is_closed_unwritten() {
    let mut world = World::one_screen();
    let (front, _watcher) = front_and_watcher(&mut world);
    assert_eq!(world.pastes_as_is(&front).as_deref(), Some(""));
}

#[test]
fn a_window_without_the_keyboard_is_not_served_even_with_input() {
    let mut world = World::one_screen();
    let back = world.window_of(Kind::Own, 7);
    let front = world.window_of(Kind::Own, 8);
    assert_eq!(world.clipboard_told(&back), None);
    assert_eq!(world.clipboard_told(&front), None);
    let watcher = world.program();
    world.ask(&watcher, |client| client.watch().unwrap());
    assert_eq!(world.watcher_told(&watcher), None);
    world.ask(&watcher, |client| client.copy_watching("tea at four").unwrap());
    assert_eq!(world.clipboard_told(&front), text());
    // The window in the back is told of the clipboard as it gets the
    // keyboard, takes the person's key, and loses the keyboard again.
    world.switch();
    assert_eq!(world.clipboard_told(&back), text());
    world.types_into(&back);
    world.switch();
    assert_eq!(world.pastes_as_is(&back).as_deref(), Some(""));
    // The window that has the keyboard is served as ever, told again
    // as it got the keyboard back.
    assert_eq!(world.clipboard_told(&front), text());
    world.types_into(&front);
    serves(&watcher);
    assert_eq!(world.pastes_as_is(&front).as_deref(), Some("tea at four"));
}

#[test]
fn a_copy_is_taken_only_with_the_serial_of_an_event_the_program_was_sent_in_the_last_second() {
    let mut world = World::one_screen();
    let front = world.window_of(Kind::Own, 7);
    assert_eq!(world.clipboard_told(&front), None);
    // A serial that no event had.
    world.types_into(&front);
    world.ask(&front, |client| client.copy_answering("wrong", u32::MAX).unwrap());
    world.copy_is_over(&front);
    assert_eq!(world.pastes_own(&front), None);
    // The serial of an event, too late.
    world.types_into(&front);
    std::thread::sleep(PASTE_WINDOW + Duration::from_millis(100));
    world.ask(&front, |client| client.copy("late").unwrap());
    world.copy_is_over(&front);
    assert_eq!(world.pastes_own(&front), None);
    // No input at all: the program was sent no event with a serial.
    let other = world.window_of(Kind::Own, 8);
    assert_eq!(world.clipboard_told(&other), None);
    world.ask(&other, |client| client.copy("none").unwrap());
    world.copy_is_over(&other);
    // With the serial of the key it was sent, a copy is taken.
    world.copies(&other, "in time");
    assert_eq!(world.clipboard_told(&other), text());
    assert_eq!(world.pastes_own(&other).as_deref(), Some("in time"));
}

#[test]
fn an_elevated_program_is_not_held_to_the_person_s_input() {
    let mut world = World::one_screen();
    let elevated = world.window_of(Kind::Elevated, 7);
    assert_eq!(world.clipboard_told(&elevated), None);
    world.ask(&elevated, |client| client.copy("root's").unwrap());
    assert_eq!(world.clipboard_told(&elevated), text());
    assert_eq!(world.pastes_as_is(&elevated).as_deref(), Some("root's"));
}
