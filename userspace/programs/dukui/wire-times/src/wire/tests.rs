// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The parser over messages written byte for byte.

use super::*;

/// An argument of a message.
enum Argument<'a> {
    U(u32),
    I(i32),
    S(&'a str),
}
use Argument::{I, S, U};

fn message(object: u32, opcode: u32, arguments: &[Argument<'_>]) -> Vec<u8> {
    let mut body = Vec::new();
    for argument in arguments {
        match argument {
            U(value) => body.extend(value.to_ne_bytes()),
            I(value) => body.extend(value.to_ne_bytes()),
            S(text) => {
                body.extend((text.len() as u32 + 1).to_ne_bytes());
                body.extend(text.as_bytes());
                body.push(0);
                body.resize(body.len().next_multiple_of(4), 0);
            }
        }
    }
    let length = (HEADER + body.len()) as u32;
    let mut message = object.to_ne_bytes().to_vec();
    message.extend((length << 16 | opcode).to_ne_bytes());
    message.extend(body);
    message
}

/// The numbers the app of these tests gives its objects.
const DISPLAY: u32 = 1;
const REGISTRY: u32 = 2;
const COMPOSITOR: u32 = 3;
const SEAT: u32 = 4;
const WM_BASE: u32 = 5;
const SURFACE: u32 = 6;
const XDG_SURFACE: u32 = 7;
const TOPLEVEL: u32 = 8;
const POINTER: u32 = 9;
const KEYBOARD: u32 = 10;
const BUFFER: u32 = 11;

fn bind(name: &str, version: u32, number: u32) -> Vec<u8> {
    message(REGISTRY, 0, &[U(1), S(name), U(version), U(number)])
}

/// The requests of an app that opens a window, with a seat of `version`.
fn opening(version: u32) -> Vec<u8> {
    [
        message(DISPLAY, 1, &[U(REGISTRY)]),
        bind("wl_compositor", 6, COMPOSITOR),
        bind("wl_seat", version, SEAT),
        bind("xdg_wm_base", 6, WM_BASE),
        message(COMPOSITOR, 0, &[U(SURFACE)]),
        message(WM_BASE, 2, &[U(XDG_SURFACE), U(SURFACE)]),
        message(XDG_SURFACE, 1, &[U(TOPLEVEL)]),
        message(SEAT, 0, &[U(POINTER)]),
        message(SEAT, 1, &[U(KEYBOARD)]),
    ]
    .concat()
}

struct App {
    parser: Parser,
    surfaces: AtomicU32,
    said: Vec<What>,
}

impl App {
    fn new(version: u32) -> App {
        let mut app = App { parser: Parser::new(), surfaces: AtomicU32::new(0), said: Vec::new() };
        app.sends(&opening(version));
        app
    }

    fn read(&mut self, side: Side, bytes: &[u8]) -> Result<(), Broken> {
        self.parser.read(side, bytes, &self.surfaces, &mut |what| self.said.push(what))
    }

    fn sends(&mut self, bytes: &[u8]) {
        self.read(Side::App, bytes).unwrap();
    }

    fn hears(&mut self, bytes: &[u8]) {
        self.read(Side::Server, bytes).unwrap();
    }

    fn said(&mut self) -> Vec<What> {
        std::mem::take(&mut self.said)
    }
}

fn enter(x: i32, y: i32) -> Vec<u8> {
    message(POINTER, 0, &[U(1), U(SURFACE), I(x * 256), I(y * 256)])
}

fn key(serial: u32, code: u32, state: u32) -> Vec<u8> {
    message(KEYBOARD, 3, &[U(serial), U(5), U(code), U(state)])
}

fn commit(pixels: bool, acked: Option<u32>) -> What {
    What::Commit { surface: 1, pixels, acked }
}

/// The events of a window: its size, a pointer and a key.
fn events() -> Vec<u8> {
    [
        message(TOPLEVEL, 0, &[I(800), I(600), U(0)]),
        message(XDG_SURFACE, 0, &[U(41)]),
        enter(10, 20),
        message(POINTER, 2, &[U(7), I(11 * 256 + 128), I(20 * 256)]),
        message(POINTER, 3, &[U(2), U(8), U(0x110), U(1)]),
        message(POINTER, 4, &[U(9), U(0), I(10 * 256)]),
        message(POINTER, 5, &[]),
        key(3, 30, 1),
    ]
    .concat()
}

fn told_events() -> Vec<What> {
    vec![
        What::Configure { surface: 1, width: 800, height: 600, serial: 41 },
        What::Motion { surface: 1, x: 10.0, y: 20.0 },
        What::Motion { surface: 1, x: 11.5, y: 20.0 },
        What::Button { code: 0x110, pressed: true },
        What::Wheel,
        What::Key { code: 30, pressed: true },
    ]
}

/// A frame drawn for the configure of serial 41, and a commit of nothing.
fn requests() -> Vec<u8> {
    [
        message(XDG_SURFACE, 4, &[U(41)]),
        message(SURFACE, 1, &[U(BUFFER), I(0), I(0)]),
        message(SURFACE, 9, &[I(0), I(0), I(800), I(600)]),
        message(SURFACE, 6, &[]),
        message(SURFACE, 1, &[U(0), I(0), I(0)]),
        message(SURFACE, 6, &[]),
        message(SURFACE, 2, &[I(0), I(0), I(1), I(1)]),
        message(SURFACE, 6, &[]),
    ]
    .concat()
}

fn told_requests() -> Vec<What> {
    vec![commit(true, Some(41)), commit(false, None), commit(true, None)]
}

#[test]
fn each_followed_message_is_told() {
    let mut app = App::new(9);
    assert_eq!(app.said(), []);
    app.hears(&events());
    assert_eq!(app.said(), told_events());
    app.sends(&requests());
    assert_eq!(app.said(), told_requests());
}

#[test]
fn a_message_cut_at_any_byte_is_read_whole() {
    let (events, requests) = (events(), requests());
    for at in 0..events.len() {
        let mut app = App::new(9);
        app.hears(&events[..at]);
        app.hears(&events[at..]);
        assert_eq!(app.said(), told_events(), "cut at {at}");
    }
    for at in 0..requests.len() {
        let mut app = App::new(9);
        app.sends(&requests[..at]);
        app.sends(&requests[at..]);
        assert_eq!(app.said(), told_requests(), "cut at {at}");
    }
}

#[test]
fn bytes_one_at_a_time_from_both_ends_are_read() {
    let mut app = App::new(9);
    let (events, requests) = (events(), requests());
    for at in 0..events.len().max(requests.len()) {
        if let Some(byte) = events.get(at) {
            app.hears(&[*byte]);
        }
        if let Some(byte) = requests.get(at) {
            app.sends(&[*byte]);
        }
    }
    let said = app.said();
    let commits: Vec<What> =
        said.iter().copied().filter(|what| matches!(what, What::Commit { .. })).collect();
    assert_eq!(commits, told_requests());
    assert_eq!(said.len(), told_events().len() + commits.len());
}

#[test]
fn a_number_used_again_after_delete_id_is_the_new_object() {
    let mut app = App::new(9);
    app.sends(&message(SURFACE, 0, &[]));
    app.hears(&message(DISPLAY, 1, &[U(SURFACE)]));
    // Nothing is known of the number until it is given anew.
    app.sends(&message(SURFACE, 6, &[]));
    assert_eq!(app.said(), []);
    app.sends(&message(COMPOSITOR, 0, &[U(SURFACE)]));
    app.sends(&message(SURFACE, 6, &[]));
    assert_eq!(app.said(), [What::Commit { surface: 2, pixels: false, acked: None }]);
    // The keyboard's number now names a buffer, whose events are no keys.
    app.hears(&message(DISPLAY, 1, &[U(KEYBOARD)]));
    app.hears(&key(1, 30, 1));
    assert_eq!(app.said(), []);
}

#[test]
fn what_is_not_followed_is_passed_by_its_length() {
    let mut app = App::new(9);
    let long = "x".repeat(5000);
    let unknown = message(999, 3, &[S(&long), U(6), U(6)]);
    let passed = [unknown, message(SURFACE, 6, &[])].concat();
    app.sends(&passed[..100]);
    app.sends(&passed[100..]);
    assert_eq!(app.said(), [commit(false, None)]);
    // So is a global of no interest, and a message cut short of arguments.
    app.sends(&bind("wl_shm", 1, BUFFER));
    app.sends(&message(BUFFER, 0, &[U(40)]));
    app.hears(&message(KEYBOARD, 3, &[U(1)]));
    assert_eq!(app.said(), []);
}

#[test]
fn a_header_that_cannot_be_ends_the_reading_and_says_so_once() {
    for length in [0, 4, 10] {
        let mut app = App::new(9);
        let mut bytes = SURFACE.to_ne_bytes().to_vec();
        bytes.extend((length << 16 | 6u32).to_ne_bytes());
        assert_eq!(app.read(Side::App, &bytes), Err(Broken), "{length}");
        assert_eq!(app.read(Side::App, &message(SURFACE, 6, &[])), Ok(()));
        app.hears(&events());
        assert_eq!(app.said(), []);
    }
}

#[test]
fn a_pointers_picture_draws_nothing_of_the_app() {
    let mut app = App::new(9);
    let cursor = 12;
    app.sends(&message(COMPOSITOR, 0, &[U(cursor)]));
    let shows = [message(cursor, 1, &[U(BUFFER), I(0), I(0)]), message(cursor, 6, &[])].concat();
    app.sends(&message(POINTER, 0, &[U(1), U(cursor), I(4), I(4)]));
    app.sends(&shows);
    // No picture at all names no surface.
    app.sends(&message(POINTER, 0, &[U(2), U(0), I(0), I(0)]));
    let hidden = What::Commit { surface: 2, pixels: false, acked: None };
    assert_eq!(app.said(), [hidden]);
}

#[test]
fn a_popup_has_the_size_of_its_own_configure() {
    let mut app = App::new(9);
    app.sends(&message(COMPOSITOR, 0, &[U(20)]));
    app.sends(&message(WM_BASE, 2, &[U(21), U(20)]));
    app.sends(&message(21, 2, &[U(22), U(XDG_SURFACE), U(23)]));
    app.hears(&message(22, 0, &[I(5), I(6), I(200), I(100)]));
    app.hears(&message(21, 0, &[U(1)]));
    let popup = What::Configure { surface: 2, width: 200, height: 100, serial: 1 };
    assert_eq!(app.said(), [popup]);
}

#[test]
fn scrolling_is_told_once_a_frame_or_each_step_without_frames() {
    let axis = |time| message(POINTER, 4, &[U(time), U(0), I(256)]);
    let frame = message(POINTER, 5, &[]);
    let mut app = App::new(5);
    // Two axes in one frame, then a lifted finger, which scrolls nothing.
    let stop = message(POINTER, 7, &[U(3), U(0)]);
    app.hears(&[axis(1), axis(1), frame.clone(), stop, frame.clone()].concat());
    assert_eq!(app.said(), [What::Wheel]);
    app.hears(&[message(POINTER, 9, &[U(0), I(120)]), axis(4), frame].concat());
    assert_eq!(app.said(), [What::Wheel]);
    let mut old = App::new(4);
    old.hears(&[axis(1), axis(2)].concat());
    assert_eq!(old.said(), [What::Wheel, What::Wheel]);
}

#[test]
fn an_input_two_objects_hear_is_told_once_and_entering_keys_are_none() {
    let mut app = App::new(9);
    app.sends(&message(SEAT, 1, &[U(30)]));
    app.sends(&message(SEAT, 0, &[U(31)]));
    app.hears(&[key(1, 30, 1), message(30, 3, &[U(1), U(5), U(30), U(1)])].concat());
    app.hears(&[enter(1, 1), message(31, 0, &[U(1), U(SURFACE), I(256), I(256)])].concat());
    app.hears(&message(KEYBOARD, 1, &[U(2), U(SURFACE), U(4), U(30)]));
    app.hears(&key(3, 30, 0));
    assert_eq!(
        app.said(),
        [
            What::Key { code: 30, pressed: true },
            What::Motion { surface: 1, x: 1.0, y: 1.0 },
            What::Key { code: 30, pressed: false },
        ]
    );
}

#[test]
fn a_motion_off_every_surface_is_none() {
    let mut app = App::new(9);
    app.hears(&enter(1, 1));
    app.hears(&message(POINTER, 1, &[U(2), U(SURFACE)]));
    app.said();
    app.hears(&message(POINTER, 2, &[U(9), I(0), I(0)]));
    assert_eq!(app.said(), []);
}
