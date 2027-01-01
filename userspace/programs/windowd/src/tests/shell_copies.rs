// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The copies that desktopd keeps (`dukovo_shell_v1`, ADR 1206): how it is
//! told the last one is, what it may read and hold, and the press of Paste
//! it asks for.

use std::io::{PipeReader, Read, pipe};
use std::os::fd::AsFd;

use input::abi::{KEY_D, KEY_LEFTMETA, KEY_V};
use sysapi::poll::wait_readable;
use window_protocols::client::{ShellCaret, ShellCopy, ShellTold as Told};
use window_protocols::shell::{CopyState, Key, Pasted, copied};
use window_test::{ContentHint, ContentPurpose, Heard, KINDS};

use super::clipboard::{app, text};
use super::desks::chord;
use super::desktopd::Desktopd;
use super::{PATIENCE, Program, World};
use crate::clients::Kind;
use crate::clipboard::input::PASTE_WINDOW;
use crate::clipboard::last::SECRET_HINT;

/// The Paste key's Linux code.
const KEY_PASTE: u32 = 135;

/// The launcher of a program of a bundle that [`app`] starts.
const NOTES: &str = "org.example.notes/main";

/// The kinds that a copy can be read as, and one that is none of them.
const ALL_KINDS: &[&str] =
    &["text/plain", "text/html", "image/png", "text/uri-list", "x-other/private"];

fn held(number: u32, app: &str, kinds: u32) -> ShellCopy {
    ShellCopy { state: CopyState::Held, number, app: app.to_owned(), kinds }
}

fn state(state: CopyState) -> ShellCopy {
    ShellCopy { state, ..ShellCopy::default() }
}

fn ended(number: u32) -> ShellCopy {
    ShellCopy { number, ..state(CopyState::ProgramEnded) }
}

/// Everything desktopd was told of the copies since this was last asked.
fn copies(world: &mut World, desktopd: &Desktopd) -> Vec<ShellCopy> {
    let told = desktopd.told(world).into_iter();
    told.filter_map(|told| if let Told::Copy(copy) = told { Some(copy) } else { None }).collect()
}

/// What desktopd was told became of its pastes since this was last asked.
fn pasted(world: &mut World, desktopd: &Desktopd) -> Vec<Pasted> {
    let told = desktopd.told(world).into_iter();
    told.filter_map(|told| if let Told::Pasted(how) = told { Some(how) } else { None }).collect()
}

/// A pipe through which desktopd asked for the copy `number` as `kind`.
fn asks(world: &mut World, desktopd: &Desktopd, number: u32, kind: u32) -> PipeReader {
    let (ours, theirs) = pipe().unwrap();
    desktopd.shell.read_copy(number, kind, theirs.as_fd()).unwrap();
    desktopd.catches_up(world);
    ours
}

/// What desktopd reads of the copy `number`, which `from` copied.
fn reads(world: &mut World, desktopd: &Desktopd, from: &Program, number: u32) -> String {
    let mut pipe = asks(world, desktopd, number, copied::TEXT);
    world.ask(from, |client| client.caught_up().unwrap());
    assert!(wait_readable(&pipe, PATIENCE).unwrap(), "nothing came");
    let mut text = String::new();
    pipe.read_to_string(&mut text).unwrap();
    text
}

/// Whether desktopd is given nothing of the copy `number`: `from`, which
/// copied last, is not even asked for it.
fn reads_nothing(world: &mut World, desktopd: &Desktopd, from: &Program, number: u32) -> bool {
    [copied::TEXT, copied::RICH, 0, u32::MAX].into_iter().all(|kind| {
        let mut pipe = asks(world, desktopd, number, kind);
        world.ask(from, |client| client.caught_up().unwrap());
        assert!(wait_readable(&pipe, PATIENCE).unwrap(), "the pipe is still open");
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes).unwrap() == 0
    })
}

/// Has `program`, whose window has the keyboard, copy `text` in `kinds`.
fn copies_as(world: &mut World, program: &Program, kinds: &'static [&str], text: &'static str) {
    world.types_into(program);
    world.ask(program, move |client| {
        client.copy_as(kinds, text).unwrap();
    });
    world.settle();
}

/// Has desktopd make a copy of `text` and offer it in the place of
/// `instead`, or for `serial`.
fn offers(world: &mut World, desktopd: &Desktopd, instead: Option<u32>, serial: u32) {
    let source = world.ask(&desktopd.program, |client| client.makes_copy("kept").unwrap());
    desktopd.shell.offer_copy(&source, instead, serial).unwrap();
    desktopd.catches_up(world);
}

/// Has desktopd paste `text` for `serial`, and returns what it was answered.
fn pastes(world: &mut World, desktopd: &Desktopd, serial: u32) -> Vec<Pasted> {
    let source = world.ask(&desktopd.program, |client| client.makes_copy("picked").unwrap());
    desktopd.shell.paste(&source, serial).unwrap();
    pasted(world, desktopd)
}

/// Whether the last copy that desktopd made was not taken.
fn is_canceled(world: &mut World, desktopd: &Desktopd) -> bool {
    world.ask(&desktopd.program, |client| {
        client.caught_up().unwrap();
        client.take_heard().contains(&Heard::CopyOver)
    })
}

/// Everything `program` heard since this was last asked.
fn heard(world: &mut World, program: &Program) -> Vec<Heard> {
    world.settle();
    world.ask(program, |client| {
        client.caught_up().unwrap();
        client.take_heard()
    })
}

/// How many times the Paste key went down and up in `heard`.
fn presses(heard: &[Heard]) -> (usize, usize) {
    let count = |down: bool| {
        let key = Heard::Key { code: KEY_PASTE, pressed: down };
        heard.iter().filter(|heard| **heard == key).count()
    };
    (count(true), count(false))
}

#[test]
fn a_copy_is_told_with_its_app_and_what_it_can_be_read_as_and_is_read_by_its_number() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let notes = world.window_of(app(false), 7);
    assert_eq!(copies(&mut world, &desktopd), [], "nothing was copied yet");
    world.copies(&notes, "tea at four");
    assert_eq!(copies(&mut world, &desktopd), [held(1, NOTES, copied::TEXT)]);
    assert_eq!(reads(&mut world, &desktopd, &notes, 1), "tea at four");
    // The kinds that are none of these are not told of.
    let own = world.window_of(Kind::Own, 8);
    copies_as(&mut world, &own, ALL_KINDS, "rich");
    assert_eq!(copies(&mut world, &desktopd), [held(2, "", 15)]);
    assert_eq!(reads(&mut world, &desktopd, &own, 2), "rich");
    assert!(reads_nothing(&mut world, &desktopd, &own, 1), "another copy took its place");
    assert!(reads_nothing(&mut world, &desktopd, &own, 3), "there is none");
}

#[test]
fn a_list_of_files_from_an_app_in_its_sandbox_is_told_to_nobody() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let notes = world.window_of(app(false), 7);
    copies_as(&mut world, &notes, ALL_KINDS, "rich");
    let kinds = copied::TEXT | copied::RICH | copied::PICTURE;
    assert_eq!(copies(&mut world, &desktopd), [held(1, NOTES, kinds)]);
    let mut files = asks(&mut world, &desktopd, 1, copied::FILES);
    world.ask(&notes, |client| client.caught_up().unwrap());
    assert!(wait_readable(&files, PATIENCE).unwrap(), "the pipe is still open");
    let mut bytes = Vec::new();
    assert_eq!(files.read_to_end(&mut bytes).unwrap(), 0);
    assert_eq!(reads(&mut world, &desktopd, &notes, 1), "rich");
}

#[test]
fn a_copy_marked_as_a_secret_is_hidden_and_none_of_its_kinds_or_bytes_reach_desktopd() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let own = world.window_of(Kind::Own, 7);
    world.copies(&own, "plain");
    assert_eq!(copies(&mut world, &desktopd), [held(1, "", copied::TEXT)]);
    copies_as(&mut world, &own, &["text/plain;charset=utf-8", SECRET_HINT], "hunter2");
    assert_eq!(copies(&mut world, &desktopd), [state(CopyState::Hidden)]);
    for number in [0, 1, 2] {
        assert!(reads_nothing(&mut world, &desktopd, &own, number), "{number}");
    }
    // Nor does it read it as a window of its own that has the keyboard.
    world.show(&desktopd.program, (320, 200), 8);
    world.ask(&desktopd.program, |client| client.use_clipboard().unwrap());
    assert_eq!(world.clipboard_told(&desktopd.program), None);
    assert_eq!(world.pastes_own(&desktopd.program), None);
    // Every other program pastes it as ever.
    let other = world.window_of(app(false), 9);
    assert!(world.clipboard_told(&other).is_some());
}

#[test]
fn a_copy_that_is_marked_as_a_secret_after_it_was_made_is_hidden_from_then_on() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let own = world.window_of(Kind::Own, 7);
    world.types_into(&own);
    let source = world.ask(&own, |client| client.copy_as(&["text/plain"], "hunter2").unwrap());
    world.settle();
    assert_eq!(copies(&mut world, &desktopd), [held(1, "", copied::TEXT)]);
    world.ask(&own, move |client| {
        source.offer(SECRET_HINT.to_owned());
        client.caught_up().unwrap();
    });
    assert_eq!(copies(&mut world, &desktopd), [state(CopyState::Hidden)]);
    assert!(reads_nothing(&mut world, &desktopd, &own, 1));
}

#[test]
fn a_copy_of_an_elevated_program_is_hidden_and_leaves_nothing_when_it_ends() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let elevated = world.window_of(Kind::Elevated, 7);
    world.copies(&elevated, "root's");
    assert_eq!(copies(&mut world, &desktopd), [state(CopyState::Hidden)]);
    assert!(reads_nothing(&mut world, &desktopd, &elevated, 1));
    drop(elevated);
    world.settle();
    assert_eq!(copies(&mut world, &desktopd), [state(CopyState::Cleared)]);
    // There is nothing to put back.
    offers(&mut world, &desktopd, Some(1), 0);
    assert!(is_canceled(&mut world, &desktopd));
}

#[test]
fn a_copy_that_its_program_takes_back_is_cleared_and_one_whose_program_ends_is_said_so() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let own = world.window_of(Kind::Own, 7);
    world.copies(&own, "one");
    assert_eq!(copies(&mut world, &desktopd), [held(1, "", copied::TEXT)]);
    world.types_into(&own);
    world.ask(&own, |client| client.clear_clipboard().unwrap());
    assert_eq!(copies(&mut world, &desktopd), [state(CopyState::Cleared)]);
    // As one does that lets go of what it copied with.
    world.types_into(&own);
    let source = world.ask(&own, |client| client.copy_as(&KINDS, "two").unwrap());
    world.settle();
    assert_eq!(copies(&mut world, &desktopd), [held(2, "", copied::TEXT)]);
    world.ask(&own, move |client| {
        source.destroy();
        client.caught_up().unwrap();
    });
    assert_eq!(copies(&mut world, &desktopd), [state(CopyState::Cleared)]);
    world.copies(&own, "three");
    assert_eq!(copies(&mut world, &desktopd), [held(3, "", copied::TEXT)]);
    drop(own);
    world.settle();
    assert_eq!(copies(&mut world, &desktopd), [ended(3)]);
}

#[test]
fn desktopd_holds_a_copy_in_the_place_of_the_one_whose_program_ended_and_of_no_other() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let reader = world.window_of(app(false), 7);
    assert_eq!(world.clipboard_told(&reader), None);
    let goes = world.window_of(Kind::Own, 8);
    world.copies(&goes, "gone with it");
    copies(&mut world, &desktopd);
    offers(&mut world, &desktopd, Some(1), 0);
    assert!(is_canceled(&mut world, &desktopd), "its program holds it still");
    drop(goes);
    world.settle();
    assert_eq!(copies(&mut world, &desktopd), [ended(1)]);
    offers(&mut world, &desktopd, Some(2), 0);
    assert!(is_canceled(&mut world, &desktopd), "that is another copy");
    offers(&mut world, &desktopd, Some(1), 0);
    assert!(!is_canceled(&mut world, &desktopd));
    assert_eq!(copies(&mut world, &desktopd), [], "its own copy is no news to it");
    // The window that got the keyboard is told, and pastes what is held.
    let hears = heard(&mut world, &reader);
    assert!(hears.contains(&Heard::Clipboard(text())), "{hears:?}");
    desktopd_serves(&desktopd);
    assert_eq!(world.pastes_own(&reader).as_deref(), Some("kept"));
    offers(&mut world, &desktopd, Some(1), 0);
    assert!(is_canceled(&mut world, &desktopd), "its place is taken");
    // What a program copies after it is the last copy again.
    world.copies(&reader, "later");
    assert_eq!(copies(&mut world, &desktopd), [held(2, NOTES, copied::TEXT)]);
    assert!(is_canceled(&mut world, &desktopd), "the one before is over");
}

/// Has desktopd write what it holds for the next program that pastes it.
fn desktopd_serves(desktopd: &Desktopd) {
    super::clipboard::serves(&desktopd.program);
}

#[test]
fn a_copy_that_was_never_told_leaves_nothing_to_put_back() {
    let mut world = World::one_screen();
    let goes = world.window_of(Kind::Own, 7);
    world.copies(&goes, "before the desktop came");
    drop(goes);
    world.settle();
    let desktopd = Desktopd::on(&mut world);
    assert_eq!(copies(&mut world, &desktopd), []);
    offers(&mut world, &desktopd, Some(1), 0);
    assert!(is_canceled(&mut world, &desktopd));
}

#[test]
fn a_desktopd_that_comes_later_is_told_of_the_copy_that_is_held() {
    let mut world = World::one_screen();
    let own = world.window_of(Kind::Own, 7);
    world.copies(&own, "still here");
    for _ in 0..2 {
        let desktopd = Desktopd::on(&mut world);
        assert_eq!(copies(&mut world, &desktopd), [held(1, "", copied::TEXT)]);
        assert_eq!(reads(&mut world, &desktopd, &own, 1), "still here");
    }
}

#[test]
fn a_desktopd_that_another_took_the_place_of_reads_and_holds_nothing() {
    let mut world = World::one_screen();
    let own = world.window_of(Kind::Own, 7);
    world.copies(&own, "not for it");
    let before = Desktopd::on(&mut world);
    let desktopd = Desktopd::on(&mut world);
    assert!(reads_nothing(&mut world, &before, &own, 1));
    let serial = desktopd.serial(&mut world);
    offers(&mut world, &before, None, serial);
    assert!(is_canceled(&mut world, &before));
    offers(&mut world, &desktopd, None, serial);
    assert!(!is_canceled(&mut world, &desktopd), "the serial is not spent");
}

#[test]
fn while_the_session_is_locked_nothing_is_told_read_or_pasted() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let own = world.window_of(Kind::Own, 7);
    let watcher = world.program();
    world.ask(&watcher, |client| client.watch().unwrap());
    world.copies(&own, "one");
    copies(&mut world, &desktopd);
    let serial = desktopd.serial(&mut world);
    let now = world.now();
    world.desktop.lock(true, now);
    desktopd.told(&mut world);
    assert!(reads_nothing(&mut world, &desktopd, &own, 1));
    offers(&mut world, &desktopd, None, serial);
    assert!(is_canceled(&mut world, &desktopd));
    assert_eq!(pastes(&mut world, &desktopd, serial), [Pasted::Refused]);
    world.ask(&watcher, |client| client.copy_watching("behind the lock").unwrap());
    assert_eq!(copies(&mut world, &desktopd), []);
    world.desktop.lock(false, now);
    assert_eq!(copies(&mut world, &desktopd), [held(2, "", copied::TEXT)]);
    // Nor is a copy put back whose program ended before the lock.
    world.ask(&watcher, |client| client.copy_watching("last").unwrap());
    copies(&mut world, &desktopd);
    drop(watcher);
    assert_eq!(copies(&mut world, &desktopd), [ended(3)]);
    world.desktop.lock(true, now);
    offers(&mut world, &desktopd, Some(3), 0);
    assert!(is_canceled(&mut world, &desktopd));
    world.desktop.lock(false, now);
    offers(&mut world, &desktopd, Some(3), 0);
    assert!(!is_canceled(&mut world, &desktopd));
}

#[test]
fn a_copy_the_person_chose_takes_their_serial_once() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    for wrong in [0, 1, u32::MAX] {
        offers(&mut world, &desktopd, None, wrong);
        assert!(is_canceled(&mut world, &desktopd), "{wrong}");
    }
    let serial = desktopd.serial(&mut world);
    offers(&mut world, &desktopd, None, serial);
    assert!(!is_canceled(&mut world, &desktopd));
    // The second of one press is not taken, and leaves the first.
    offers(&mut world, &desktopd, None, serial);
    let over = world.ask(&desktopd.program, |client| {
        client.take_heard().iter().filter(|heard| **heard == Heard::CopyOver).count()
    });
    assert_eq!(over, 1);
    let reader = world.window_of(Kind::Own, 7);
    assert_eq!(world.clipboard_told(&reader), text());
}

#[test]
fn paste_presses_the_paste_key_once_in_the_window_the_person_works_in() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let window = world.window_of(app(false), 7);
    let serial = desktopd.serial(&mut world);
    heard(&mut world, &window);
    assert_eq!(pastes(&mut world, &desktopd, serial), [Pasted::Pressed]);
    let hears = heard(&mut world, &window);
    assert_eq!(presses(&hears), (1, 1), "{hears:?}");
    // The press is input of the person's: what it pastes is served.
    desktopd_serves(&desktopd);
    assert_eq!(world.pastes_as_is(&window).as_deref(), Some("picked"));
    assert_eq!(pastes(&mut world, &desktopd, serial), [Pasted::Refused], "it is spent");
    assert!(is_canceled(&mut world, &desktopd));
    assert_eq!(presses(&heard(&mut world, &window)), (0, 0));
}

#[test]
fn a_serial_that_is_late_or_no_panel_s_pastes_and_copies_nothing() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let window = world.window_of(app(false), 7);
    world.types_into(&window);
    let theirs = world.ask(&window, |client| client.input_serial().unwrap());
    for wrong in [theirs, 0, 1, theirs.wrapping_add(1), u32::MAX] {
        assert_eq!(pastes(&mut world, &desktopd, wrong), [Pasted::Refused], "{wrong}");
        assert!(is_canceled(&mut world, &desktopd), "{wrong}");
    }
    let serial = desktopd.serial(&mut world);
    std::thread::sleep(PASTE_WINDOW);
    assert_eq!(pastes(&mut world, &desktopd, serial), [Pasted::Refused]);
    assert_eq!(presses(&heard(&mut world, &window)), (0, 0));
    // It was told that the clipboard is empty, and pastes nothing.
    assert_eq!(world.pastes_as_is(&window), None);
}

#[test]
fn an_elevated_window_is_never_given_the_press_and_the_copy_is_made() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let elevated = world.window_of(Kind::Elevated, 7);
    let serial = desktopd.serial(&mut world);
    heard(&mut world, &elevated);
    assert_eq!(pastes(&mut world, &desktopd, serial), [Pasted::Elevated]);
    let hears = heard(&mut world, &elevated);
    assert_eq!(presses(&hears), (0, 0), "{hears:?}");
    assert!(hears.contains(&Heard::Clipboard(text())), "{hears:?}");
}

#[test]
fn with_no_window_that_has_the_keyboard_the_copy_is_made_and_nothing_is_pressed() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let window = world.window_of(app(false), 7);
    // The desk is cleared: no window is worked in.
    chord(&mut world, &[KEY_LEFTMETA], KEY_D);
    let serial = desktopd.serial(&mut world);
    assert_eq!(pastes(&mut world, &desktopd, serial), [Pasted::NoWindow]);
    assert!(!is_canceled(&mut world, &desktopd));
    assert_eq!(presses(&heard(&mut world, &window)), (0, 0));
}

#[test]
fn super_and_v_goes_to_desktopd_with_the_place_of_the_text_cursor() {
    let mut world = World::one_screen();
    let window = world.window_of(app(false), 7);
    let desktopd = Desktopd::on(&mut world);
    let place = |world: &mut World| {
        chord(world, &[KEY_LEFTMETA], KEY_V);
        let told = desktopd.told(world).into_iter();
        let carets: Vec<Option<ShellCaret>> = told
            .filter_map(|told| if let Told::Caret(caret) = told { Some(caret) } else { None })
            .collect();
        let keys: Vec<Key> = desktopd.keys.pressed().iter().map(|pressed| pressed.key).collect();
        assert_eq!((carets.len(), &keys[..]), (1, &[Key::Clipboard][..]));
        carets[0]
    };
    assert_eq!(place(&mut world), None, "the window says nothing of a cursor");
    world.ask(&window, |client| {
        client.use_text_input().unwrap();
        client.caught_up().unwrap();
        let (purpose, hints) = (ContentPurpose::Normal, ContentHint::empty());
        client.enable_text_input(purpose, hints, "", 0).unwrap();
        client.place_text_cursor((40, 30), (1, 16)).unwrap();
        client.caught_up().unwrap();
    });
    let (left, top) = super::middle((320, 200));
    let at = (left as i32 + 40, top as i32 + 30);
    let caret = ShellCaret { at, size: (1, 16) };
    assert_eq!(place(&mut world), Some(caret));
    // No program has the desktop open a panel anywhere else.
    world.ask(&window, |client| {
        client.place_text_cursor((4000, 30), (1, 16)).unwrap();
        client.caught_up().unwrap();
    });
    assert_eq!(place(&mut world), None);
    // A window that is behind says nothing.
    let _front = world.window_of(Kind::Own, 8);
    assert_eq!(place(&mut world), None);
}
