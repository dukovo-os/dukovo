// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop as a person's session: Ctrl+Alt+T and the help line of
//! an empty desktop, the record of real input that confirming the
//! person depends on, the sign-out and its sheet, and the picture
//! under sessiond's prompt. What the programs and sessiond say through
//! the session objects is tested beside `session_protocol`, with
//! objects made up.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use display::screen_link::Says;
use input::abi::{
    BTN_LEFT, KEY_A, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFTALT, KEY_LEFTCTRL, KEY_T, KEY_UP,
};
use window_protocols::shell::{manager, session};
use window_test::Heard;

use super::direct::fills;
use super::{PERSON, Program, World};
use crate::clients::{Kind, Serves, Who};
use crate::keys::Chord;
use crate::screens::BACKGROUND;
use crate::tips::{HELP_CONSOLE, HELP_SESSION, help};

const SECOND: u64 = 1_000_000_000;

/// A desktop with a window of a program that has no session object,
/// titled `title`, and the program.
fn with_a_window(title: &'static str) -> (World, Program) {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 3);
    world.ask(&program, move |client| client.title(title).unwrap());
    world.settle();
    (world, program)
}

/// Has the desktop sign out, and waits out the time the programs have,
/// so that the sheet shows for the window that stays open.
fn signs_out_to_the_sheet(world: &mut World) {
    let now = world.now();
    world.desktop.sign_out(now, false);
    world.desktop.sign_out_step(now);
    assert!(world.desktop.sheet_rows().is_none());
    world.desktop.sign_out_step(now + 6 * SECOND);
    assert_eq!(world.desktop.take_says(), [Says::SignOutHeld]);
}

/// The place of the row of the sheet that says `words`.
fn row_of(world: &World, words: &str) -> (i32, i32) {
    let rows = world.desktop.sheet_rows().expect("the sheet does not show");
    let area = rows.iter().find(|row| row.0 == words).and_then(|row| row.2);
    let area = area.unwrap_or_else(|| panic!("no row {words:?} in {rows:?}"));
    (area.loc.x + area.size.w / 2, area.loc.y + area.size.h / 2)
}

#[test]
fn ctrl_alt_t_asks_for_a_terminal_and_reaches_no_program() {
    let (mut world, program) = with_a_window("Notes");
    world.key(KEY_LEFTCTRL, true);
    world.key(KEY_LEFTALT, true);
    assert_eq!(world.desktop.asked(), []);
    world.tap(KEY_T);
    assert_eq!(world.desktop.asked(), [Chord::Terminal]);
    world.key(KEY_LEFTALT, false);
    world.key(KEY_LEFTCTRL, false);
    world.tap(KEY_A);
    let told = world.told(&program);
    let typed =
        |heard: &&Heard| matches!(heard, Heard::Key { code, .. } if *code == u32::from(KEY_T));
    assert_eq!(told.iter().filter(typed).count(), 0, "{told:?}");
    assert!(told.contains(&Heard::Key { code: u32::from(KEY_A), pressed: true }), "{told:?}");
}

#[test]
fn the_help_line_shows_while_no_window_is_open_and_the_desktop_is_not_locked() {
    let mut world = World::one_screen();
    assert_eq!(world.desktop.help_words(), Some(HELP_CONSOLE));
    let program = world.program();
    world.show(&program, (320, 200), 3);
    assert_eq!(world.desktop.help_words(), None);
    world.ask(&program, |client| client.close_window().unwrap());
    world.settle();
    assert_eq!(world.desktop.help_words(), Some(HELP_CONSOLE));
    let now = world.now();
    world.desktop.lock(true, now);
    assert_eq!(world.desktop.help_words(), None);
    world.desktop.lock(false, now);
    assert_eq!(world.desktop.help_words(), Some(HELP_CONSOLE));
}

#[test]
fn a_screen_session_s_help_line_also_says_where_to_lock_or_sign_out() {
    let mut world = World::one_screen();
    world.desktop.serve_a_screen_session();
    world.settle();
    assert_eq!(world.desktop.help_words(), Some(HELP_SESSION));
    assert_eq!(
        HELP_SESSION,
        "Press Ctrl+Alt+T to open a terminal. \
         Press Ctrl+Alt+Delete to lock, sign out or shut down."
    );
    assert_eq!(HELP_CONSOLE, "Press Ctrl+Alt+T to open a terminal.");
}

#[test]
fn only_a_press_given_to_a_program_counts_as_real_input_for_it() {
    let (mut world, _program) = with_a_window("Notes");
    assert!(!world.desktop.had_real_input());
    // A press on the title bar is the window manager's: the program is
    // given nothing.
    world.click(512, 280);
    assert!(!world.desktop.had_real_input());
    world.tap(KEY_A);
    assert!(world.desktop.had_real_input());
    // The press of a pointer's button on the program's own pixels.
    let (mut world, _program) = with_a_window("Notes");
    world.point(512, 384);
    world.button(BTN_LEFT, true);
    world.button(BTN_LEFT, false);
    assert!(world.desktop.had_real_input());
}

#[test]
fn a_sign_out_with_no_window_open_says_ready_at_once() {
    let mut world = World::one_screen();
    let now = world.now();
    world.desktop.sign_out(now, false);
    world.desktop.sign_out_step(now);
    assert_eq!(world.desktop.take_says(), [Says::SignOutReady]);
    assert!(world.desktop.sheet_rows().is_none());
}

#[test]
fn a_program_with_no_session_object_is_asked_to_close_and_a_window_left_open_shows_the_sheet() {
    let (mut world, program) = with_a_window("Letter");
    let now = world.now();
    world.desktop.sign_out(now, false);
    let heard = world.heard(&program, |heard| matches!(heard, Heard::Close));
    assert!(matches!(heard.last(), Some(Heard::Close)));
    world.desktop.sign_out_step(now);
    assert!(world.desktop.sheet_rows().is_none());
    assert!(world.desktop.take_says().is_empty());
    // The window is still there when the time is over.
    world.desktop.sign_out_step(now + 6 * SECOND);
    let rows = world.desktop.sheet_rows().expect("the sheet shows");
    let words: Vec<(&str, &str)> =
        rows.iter().map(|(words, key, _)| (words.as_str(), key.as_str())).collect();
    assert_eq!(
        words,
        [
            ("These windows have unsaved work", ""),
            ("A program: Letter", "Show"),
            ("Sign out anyway", ""),
            ("Cancel", ""),
        ]
    );
    assert_eq!(world.desktop.take_says(), [Says::SignOutHeld]);
}

#[test]
fn cancel_has_the_keys_first_and_esc_is_cancel() {
    let (mut world, _program) = with_a_window("Letter");
    signs_out_to_the_sheet(&mut world);
    world.tap(KEY_ENTER);
    assert_eq!(world.desktop.take_says(), [Says::SignOutCanceled]);
    assert!(world.desktop.sheet_rows().is_none());
    signs_out_to_the_sheet(&mut world);
    world.tap(KEY_ESC);
    assert_eq!(world.desktop.take_says(), [Says::SignOutCanceled]);
    assert!(world.desktop.sheet_rows().is_none());
}

#[test]
fn sign_out_anyway_says_ready_with_the_keys_or_the_pointer() {
    let (mut world, _program) = with_a_window("Letter");
    signs_out_to_the_sheet(&mut world);
    world.tap(KEY_UP);
    world.tap(KEY_ENTER);
    assert_eq!(world.desktop.take_says(), [Says::SignOutReady]);
    assert!(world.desktop.sheet_rows().is_none());
    // A press beside the sheet does nothing.
    signs_out_to_the_sheet(&mut world);
    world.click(5, 5);
    assert!(world.desktop.sheet_rows().is_some());
    let (x, y) = row_of(&world, "Sign out anyway");
    world.click(x, y);
    assert_eq!(world.desktop.take_says(), [Says::SignOutReady]);
    assert!(world.desktop.sheet_rows().is_none());
}

#[test]
fn show_ends_the_sign_out_and_gives_the_window_the_keyboard() {
    let (mut world, program) = with_a_window("Letter");
    let other = world.program();
    world.show(&other, (200, 120), 4);
    world.ask(&other, |client| client.title("Todo").unwrap());
    world.settle();
    // The window the person works in is the one that showed last.
    assert_eq!(world.desktop.active_title().as_deref(), Some("Todo"));
    signs_out_to_the_sheet(&mut world);
    let rows = world.desktop.sheet_rows().expect("the sheet shows");
    assert_eq!(rows.iter().filter(|row| row.1 == "Show").count(), 2);
    world.tap(KEY_UP);
    world.tap(KEY_UP);
    world.tap(KEY_UP);
    world.tap(KEY_ENTER);
    assert_eq!(world.desktop.take_says(), [Says::SignOutCanceled]);
    assert!(world.desktop.sheet_rows().is_none());
    assert_eq!(world.desktop.active_title().as_deref(), Some("Letter"));
    drop(program);
}

#[test]
fn a_press_on_a_show_row_shows_that_window() {
    let (mut world, _program) = with_a_window("Letter");
    let other = world.program();
    world.show(&other, (200, 120), 4);
    world.ask(&other, |client| client.title("Todo").unwrap());
    world.settle();
    signs_out_to_the_sheet(&mut world);
    let (x, y) = row_of(&world, "A program: Letter");
    world.click(x, y);
    assert_eq!(world.desktop.take_says(), [Says::SignOutCanceled]);
    assert_eq!(world.desktop.active_title().as_deref(), Some("Letter"));
}

#[test]
fn the_sheet_goes_when_the_session_locks_and_a_forced_sign_out_never_shows_it() {
    let (mut world, _program) = with_a_window("Letter");
    signs_out_to_the_sheet(&mut world);
    let now = world.now();
    world.desktop.lock(true, now);
    assert!(world.desktop.sheet_rows().is_none());
    // The lock ends the sign-out as a cancel would, and sessiond, which
    // waits for its end, is told.
    assert_eq!(world.desktop.take_says(), [Says::SignOutCanceled]);
    world.desktop.lock(false, now);
    let now = world.now();
    world.desktop.sign_out(now, true);
    world.desktop.sign_out_step(now + 4 * SECOND);
    assert!(world.desktop.take_says().is_empty(), "the window may still close");
    world.desktop.sign_out_step(now + 5 * SECOND);
    assert!(world.desktop.sheet_rows().is_none());
    assert_eq!(world.desktop.take_says(), [Says::SignOutReady]);
}

#[test]
fn a_second_sign_out_puts_the_sheet_away_and_waits_again() {
    let (mut world, _program) = with_a_window("Letter");
    signs_out_to_the_sheet(&mut world);
    let now = world.now();
    world.desktop.sign_out(now, false);
    assert!(world.desktop.sheet_rows().is_none());
    assert_eq!(world.desktop.sign_out_due(), Some(now + 5 * SECOND));
    world.desktop.sign_out_step(now + 5 * SECOND);
    assert!(world.desktop.sheet_rows().is_some());
    let _ = KEY_DOWN;
}

#[test]
fn the_keys_of_a_sheet_reach_no_program() {
    let (mut world, program) = with_a_window("Letter");
    world.told(&program);
    signs_out_to_the_sheet(&mut world);
    world.tap(KEY_A);
    world.tap(KEY_ESC);
    let told = world.told(&program);
    assert!(!told.iter().any(|heard| matches!(heard, Heard::Key { .. })), "{told:?}");
}

#[test]
fn the_picture_under_a_prompt_is_the_first_screen_s_frame_scaled_down() {
    let mut world = World::one_screen();
    let (width, frame) = world.desktop.shows(0);
    assert_eq!(width, 1024);
    let picture = world.desktop.picture(4, 2).expect("a frame was composed");
    assert_eq!(picture.len(), 4 * 2 * 4);
    // Each pixel is the average of a block of 256 by 384 of the frame,
    // byte for byte, in the frame's byte order.
    for (place, pixel) in picture.chunks(4).enumerate() {
        let (left, top) = (place % 4 * 256, place / 4 * 384);
        for (byte, &got) in pixel.iter().enumerate() {
            let mut sum = 0usize;
            for y in top..top + 384 {
                for x in left..left + 256 {
                    sum += usize::from(frame[(y * 1024 + x) * 4 + byte]);
                }
            }
            assert_eq!(usize::from(got), sum / (256 * 384), "pixel {place}, byte {byte}");
        }
    }
    // The ground is nearly the desktop's own color.
    let ground = [BACKGROUND[2], BACKGROUND[1], BACKGROUND[0]];
    for (&got, want) in picture[..3].iter().zip(ground) {
        assert!(got.abs_diff(want) <= 8, "{picture:?}");
    }
}

#[test]
fn a_screen_that_shows_a_program_s_buffer_has_no_picture_to_give() {
    let mut world = World::one_screen();
    let program = world.program();
    fills(&mut world, &program, 6);
    assert!(world.desktop.straight(0).0.is_some());
    assert_eq!(world.desktop.picture(4, 2), None);
}

/// A program that speaks the protocol's bytes itself, as a client
/// library would: the requests it sends and the events it is sent.
struct Raw {
    wire: UnixStream,
    /// What the desktop offers, by the number it is bound by.
    globals: Vec<(u32, String)>,
}

/// A message of `object`'s request or event `opcode`, with `args`.
fn message(object: u32, opcode: u16, args: &[u8]) -> Vec<u8> {
    let size = u32::try_from(8 + args.len()).unwrap();
    let mut bytes = Vec::from(object.to_ne_bytes());
    bytes.extend((size << 16 | u32::from(opcode)).to_ne_bytes());
    bytes.extend(args);
    bytes
}

/// A string argument: its length with the NUL, then the bytes, padded.
fn string(text: &str) -> Vec<u8> {
    let mut bytes = Vec::from(u32::try_from(text.len() + 1).unwrap().to_ne_bytes());
    bytes.extend(text.as_bytes());
    bytes.resize(4 + (text.len() + 1).next_multiple_of(4), 0);
    bytes
}

fn words(numbers: &[u32]) -> Vec<u8> {
    numbers.iter().flat_map(|number| number.to_ne_bytes()).collect()
}

impl Raw {
    /// A program that connected to `world`'s desktop.
    fn connect(world: &mut World) -> Raw {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let who = Who { user: PERSON, process: 0, kind: Kind::Own };
        world.desktop.take_in(ours, who).unwrap();
        Raw::on(world, theirs)
    }

    /// desktopd, which connected to `world`'s desktop.
    fn desktopd(world: &mut World) -> Raw {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let who = Who { user: PERSON, process: 0, kind: Kind::Own };
        world.desktop.take_in_started(ours, who, Serves::Desktop).unwrap();
        Raw::on(world, theirs)
    }

    /// The program whose end of its connection is `theirs`.
    fn on(world: &mut World, theirs: UnixStream) -> Raw {
        theirs.set_nonblocking(true).unwrap();
        let mut raw = Raw { wire: theirs, globals: Vec::new() };
        raw.send(world, &message(1, 1, &words(&[2])));
        for (_, _, body) in raw.events() {
            let length = u32::from_ne_bytes(body[4..8].try_into().unwrap()) as usize;
            let name = String::from_utf8(body[8..8 + length - 1].to_vec()).unwrap();
            raw.globals.push((u32::from_ne_bytes(body[..4].try_into().unwrap()), name));
        }
        raw
    }

    fn send(&mut self, world: &mut World, bytes: &[u8]) {
        self.wire.write_all(bytes).unwrap();
        for _ in 0..3 {
            world.turn();
        }
    }

    /// The events sent since this was last asked: the object, the
    /// event's number and its arguments.
    fn events(&mut self) -> Vec<(u32, u16, Vec<u8>)> {
        let mut bytes = Vec::new();
        let _ = self.wire.read_to_end(&mut bytes);
        let mut events = Vec::new();
        let mut at = 0;
        while at + 8 <= bytes.len() {
            let object = u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap());
            let head = u32::from_ne_bytes(bytes[at + 4..at + 8].try_into().unwrap());
            let size = (head >> 16) as usize;
            events.push((object, (head & 0xffff) as u16, bytes[at + 8..at + size].to_vec()));
            at += size;
        }
        events
    }

    /// Binds the global `interface` of `version` as the object `id`.
    fn bind(&mut self, world: &mut World, interface: &str, version: u32, id: u32) {
        let found = self.globals.iter().find(|(_, offered)| offered == interface);
        let name = found.map(|(name, _)| *name);
        let name = name.unwrap_or_else(|| panic!("the desktop offers no {interface}"));
        let mut args = words(&[name]);
        args.extend(string(interface));
        args.extend(words(&[version, id]));
        self.send(world, &message(2, 0, &args));
    }
}

/// The numbers of an event's arguments.
fn numbers(body: &[u8]) -> Vec<u32> {
    body.chunks(4).map(|word| u32::from_ne_bytes(word.try_into().unwrap())).collect()
}

#[test]
fn a_program_that_binds_the_session_gets_an_object_that_hears_and_asks_by_the_protocol_s_numbers() {
    let mut world = World::one_screen();
    let mut raw = Raw::connect(&mut world);
    // The manager is offered at version 2, and the first version's
    // request is not taken from one that bound it.
    raw.bind(&mut world, "dukovo_session_manager_v1", 2, 3);
    raw.send(&mut world, &message(3, 2, &words(&[4])));
    let state = raw.events();
    assert_eq!(state.len(), 1, "{state:?}");
    assert_eq!((state[0].0, state[0].1), (4, 0));
    // The desktop of the tests is in front.
    assert_eq!(numbers(&state[0].2), [0, 1]);
    // A change of the session's state is sent to the object.
    let now = world.now();
    world.desktop.lock(true, now);
    for _ in 0..3 {
        world.turn();
    }
    let told = raw.events();
    assert_eq!(
        told.iter().map(|(object, opcode, _)| (*object, *opcode)).collect::<Vec<_>>(),
        [(4, 0)]
    );
    assert_eq!(numbers(&told[0].2), [1, 1]);
    world.desktop.lock(false, now);
    raw.events();
    // A sign-out reaches it with its serial, and `done` is the program's
    // answer that lets the session go on: nothing is open.
    world.turn();
    let now = world.now();
    world.desktop.sign_out(now, false);
    world.desktop.sign_out_step(now);
    assert!(world.desktop.take_says().is_empty());
    for _ in 0..3 {
        world.turn();
    }
    let told = raw.events();
    let signing = told.iter().find(|(object, opcode, _)| (*object, *opcode) == (4, 1));
    assert_eq!(numbers(&signing.expect("signing_out was not sent").2), [1, 0]);
    // A `done` of another serial changes nothing; the right one does.
    raw.send(&mut world, &message(4, 2, &words(&[7])));
    world.desktop.sign_out_step(now);
    assert!(world.desktop.take_says().is_empty());
    raw.send(&mut world, &message(4, 2, &words(&[1])));
    world.desktop.sign_out_step(now);
    assert_eq!(world.desktop.take_says(), [Says::SignOutReady]);
}

#[test]
fn desktopd_hears_of_a_sign_out_before_any_program_does() {
    let mut world = World::one_screen();
    // Its connection has the desktop's words and a program's, in order.
    let mut raw = Raw::desktopd(&mut world);
    raw.bind(&mut world, "dukovo_session_manager_v1", 2, 3);
    raw.send(&mut world, &message(3, 2, &words(&[4])));
    raw.bind(&mut world, "dukovo_shell_manager_v1", 1, 5);
    raw.events();
    let now = world.now();
    world.desktop.sign_out(now, false);
    for _ in 0..3 {
        world.turn();
    }
    let told = raw.events();
    let place = |object, opcode| {
        told.iter().position(|(its, number, _)| (*its, *number) == (object, opcode)).unwrap()
    };
    let (session, signing_out) = (place(5, manager::SESSION), place(4, 1));
    assert!(session < signing_out, "{told:?}");
    assert_eq!(numbers(&told[session].2), [session::FRONT | session::SIGNING_OUT]);
}

#[test]
fn a_request_to_confirm_the_person_is_answered_unavailable_at_once_when_it_cannot_be_asked() {
    let mut world = World::one_screen();
    let mut raw = Raw::connect(&mut world);
    raw.bind(&mut world, "dukovo_session_manager_v1", 2, 3);
    raw.send(&mut world, &message(3, 2, &words(&[4])));
    raw.bind_compositor(&mut world);
    // A surface that is no window is no window of the program's.
    let ask = |reason: &str| {
        let mut args = words(&[9, 6]);
        args.extend(string(reason));
        args.extend(words(&[60_000]));
        message(4, 3, &args)
    };
    raw.events();
    raw.send(&mut world, &ask("Change who may sign in"));
    let answer = &raw.events()[0];
    assert_eq!((answer.0, answer.1), (4, 4));
    let sent = numbers(&answer.2);
    assert_eq!((sent[0], sent[1]), (9, 2));
    let reason = std::str::from_utf8(&answer.2[12..12 + sent[2] as usize - 1]).unwrap();
    assert_eq!(reason, "The session has no sign-in screen to confirm on.");
    // With sessiond there, the surface is what is looked at.
    world.desktop.sessiond_is_there(true);
    raw.send(&mut world, &ask("Change who may sign in"));
    let answer = &raw.events()[0];
    assert_eq!(numbers(&answer.2)[..2], [9, 2]);
    assert!(String::from_utf8_lossy(&answer.2[12..]).contains("not one of this program"));
    assert!(world.desktop.take_says().is_empty());
}

impl Raw {
    /// Binds `wl_compositor` as the object 5 and makes the surface 6.
    fn bind_compositor(&mut self, world: &mut World) {
        self.bind(world, "wl_compositor", 4, 5);
        self.send(world, &message(5, 0, &words(&[6])));
    }
}

#[test]
fn the_help_line_names_the_keys_that_open_a_terminal_now() {
    let keys = Some("Super+E");
    assert_eq!(help(false, keys), "Press Super+E to open a terminal.");
    let secure = "Press Ctrl+Alt+Delete to lock, sign out or shut down.";
    assert_eq!(help(true, keys), format!("Press Super+E to open a terminal. {secure}"));
    assert_eq!((&*help(true, None), &*help(false, None)), (secure, ""));
}
