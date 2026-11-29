// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clipboard (ADR 0844): what one program copied another pastes,
//! told to the program with the keyboard and to the programs that
//! watch, and what an elevated program copied to elevated programs
//! alone (ADR 0843).

use std::sync::Arc;

use input::abi::{KEY_LEFTALT, KEY_TAB};
use window_test::{Heard, KINDS};

use super::{PATIENCE, Program, World};
use crate::clients::{App, Kind};

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

/// A program of a bundle, which the person gave `clipboard.read` or
/// did not.
fn app(reads_clipboard: bool) -> Kind {
    Kind::App(Arc::new(App { id: "org.example.notes".to_owned(), reads_clipboard }))
}

/// What a program is told of a clipboard that holds a text.
fn text() -> Option<Vec<String>> {
    Some(KINDS.map(str::to_owned).to_vec())
}

/// Has `from`, which copied, write its text for the next program that
/// pastes it, without waiting for that.
fn serves(from: &Program) {
    from.jobs.send(Box::new(|client| client.serve(PATIENCE).unwrap())).unwrap();
}

impl World {
    /// Starts a program that is `kind` to the desktop and shows its
    /// window, which has the keyboard then; the program is told of the
    /// clipboard from then on.
    fn window_of(&mut self, kind: Kind, seed: u32) -> Program {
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

    /// What `into` pastes, which `from`, another program, copied.
    fn pastes(&mut self, from: &Program, into: &Program) -> Option<String> {
        serves(from);
        self.pastes_own(into)
    }

    /// What `program` pastes when the clipboard holds nothing for it,
    /// or its own copy, which it writes itself while it waits.
    fn pastes_own(&mut self, program: &Program) -> Option<String> {
        self.ask(program, |client| client.paste(PATIENCE).unwrap())
    }

    /// Whether `program` hears that its copy is over.
    fn copy_is_over(&mut self, program: &Program) {
        self.ask(program, |client| {
            client.wait(PATIENCE, |heard| (*heard == Heard::CopyOver).then_some(())).unwrap();
        });
    }

    /// Gives the keyboard to the window used before the one that has
    /// it.
    fn switch(&mut self) {
        self.chord(KEY_LEFTALT, KEY_TAB);
        self.settle();
    }
}

#[test]
fn what_one_window_copies_another_pastes() {
    let mut world = World::one_screen();
    let first = world.window_of(Kind::Own, 7);
    assert_eq!(world.clipboard_told(&first), None, "a new desktop's clipboard is empty");
    world.ask(&first, |client| client.copy("tea at four").unwrap());
    assert_eq!(world.clipboard_told(&first), text());
    // The second is told as it gets the keyboard, and pastes what the
    // first keeps.
    let second = world.window_of(app(false), 8);
    assert_eq!(world.clipboard_told(&second), text());
    assert_eq!(world.pastes(&first, &second).as_deref(), Some("tea at four"));
    // A program pastes its own copy as any other's.
    world.ask(&second, |client| client.copy("and cake").unwrap());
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
    world.ask(&front, |client| client.copy("from the front").unwrap());
    assert_eq!(world.clipboard_told(&front), text());
    assert_eq!(world.pastes_own(&front).as_deref(), Some("from the front"));
}

#[test]
fn what_an_elevated_program_copies_is_an_elevated_program_s_alone() {
    let mut world = World::one_screen();
    let own = world.window_of(Kind::Own, 7);
    assert_eq!(world.clipboard_told(&own), None);
    world.ask(&own, |client| client.copy("the person's").unwrap());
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
    world.ask(&own, |client| client.copy("the person's again").unwrap());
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
    world.ask(&front, |client| client.copy("one").unwrap());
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
    world.ask(&goes, |client| client.copy("gone with it").unwrap());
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
    world.ask(&program, |client| client.copy("copied instead").unwrap());
    assert_eq!(world.clipboard_told(&program), text());
    assert_eq!(world.pastes_own(&program).as_deref(), Some("copied instead"));
}
