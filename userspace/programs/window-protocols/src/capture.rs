// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_capture_v1`: the pictures of a screen or a window that an app is
//! given, once the person picked which, and the one color that they point at
//! (ADR 1274, `protocols/dukovo-capture-v1.xml`).

use wayland_backend::protocol::ArgumentType::{Fd, Int, NewId, Object, Str, Uint};
use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

use crate::WL_SURFACE;

/// How many frames a second a stream has at the most: what the fastest
/// screens show.
pub const RATE_MOST: u32 = 240;

/// How many characters a token has, each a hexadecimal digit: 32 random
/// bytes, which nobody guesses.
pub const TOKEN_CHARS: usize = 64;

/// How many frames are with a program at a time.
pub const FRAMES: usize = 2;

/// How many bytes the reason has at the most for which a program wants a
/// color.
pub const REASON_MOST: usize = 400;

const fn makes(
    name: &'static str,
    signature: &'static [ArgumentType],
    child_interface: Option<&'static Interface>,
) -> MessageDesc {
    MessageDesc {
        name,
        signature,
        since: 1,
        is_destructor: false,
        child_interface,
        arg_interfaces: &[],
    }
}

const fn message(name: &'static str, signature: &'static [ArgumentType]) -> MessageDesc {
    makes(name, signature, None)
}

/// The request `destroy`, the first of both interfaces.
const DESTROY_MESSAGE: MessageDesc = MessageDesc { is_destructor: true, ..message("destroy", &[]) };

/// `dukovo_capture_v1`: the global a program binds to capture.
pub static CAPTURE: Interface = Interface {
    name: "dukovo_capture_v1",
    version: 1,
    requests: &[
        DESTROY_MESSAGE,
        makes("pick", &[NewId, Uint, Uint, Uint, Uint, Uint], Some(&STREAM)),
        makes("restore", &[NewId, Str(AllowNull::No), Uint, Uint, Uint], Some(&STREAM)),
        MessageDesc {
            arg_interfaces: &[&WL_SURFACE],
            ..makes(
                "pick_color",
                &[NewId, Object(AllowNull::No), Str(AllowNull::No), Uint],
                Some(&COLOR),
            )
        },
    ],
    events: &[],
    c_ptr: None,
};

/// `dukovo_capture_stream_v1`: one capture.
pub static STREAM: Interface = Interface {
    name: "dukovo_capture_stream_v1",
    version: 1,
    requests: &[DESTROY_MESSAGE, message("release", &[Uint])],
    events: &[
        message("chosen", &[Uint, Str(AllowNull::No)]),
        message("memory", &[Fd, Uint]),
        message("changed", &[Uint, Uint, Uint, Uint]),
        message("pointer", &[Int, Int, Uint]),
        message("frame", &[Uint, Uint, Uint, Uint, Uint, Uint, Uint, Uint]),
        message("ended", &[Uint]),
    ],
    c_ptr: None,
};

/// `dukovo_capture_color_v1`: one color that the person points at.
pub static COLOR: Interface = Interface {
    name: "dukovo_capture_color_v1",
    version: 1,
    requests: &[DESTROY_MESSAGE],
    events: &[message("color", &[Uint]), message("ended", &[Uint])],
    c_ptr: None,
};

/// What a capture is of: the bits of `sources`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Kind {
    /// A whole screen.
    Screen = 1,
    /// One window.
    Window = 2,
    /// A part of a screen, for a picture alone.
    Area = 4,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Screen, Kind::Window, Kind::Area];

    /// The kind the number `number` stands for.
    #[must_use]
    pub fn of(number: u32) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| *kind as u32 == number)
    }
}

/// Whether a capture is one picture or a stream of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum How {
    /// One frame.
    Picture = 0,
    /// A frame each time it changes.
    Stream = 1,
}

/// Where the pointer of a capture is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Pointer {
    /// In the frames.
    Drawn = 0,
    /// Nowhere.
    Hidden = 1,
    /// Told beside each frame.
    Beside = 2,
}

/// What a program asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asks {
    /// What the person may pick, at least one.
    pub sources: Vec<Kind>,
    /// Whether it is one picture.
    pub how: How,
    /// Where the pointer is.
    pub pointer: Pointer,
    /// How many frames a second it wants at the most, or 0 for as many as
    /// the screen shows.
    pub max_rate: u32,
}

impl Asks {
    /// What the numbers of the request `pick` ask for, or none for numbers
    /// that the protocol does not name: another source, no source, or an
    /// area that is streamed.
    #[must_use]
    pub fn of([sources, how, pointer, max_rate]: [u32; 4]) -> Option<Asks> {
        let named: Vec<Kind> =
            Kind::ALL.into_iter().filter(|kind| sources & *kind as u32 != 0).collect();
        let how = match how {
            0 => How::Picture,
            1 => How::Stream,
            _ => return None,
        };
        let pointer = match pointer {
            0 => Pointer::Drawn,
            1 => Pointer::Hidden,
            2 => Pointer::Beside,
            _ => return None,
        };
        let asks = Asks { sources: named, how, pointer, max_rate: max_rate.min(RATE_MOST) };
        let area = asks.sources.contains(&Kind::Area);
        let known = !asks.sources.is_empty() && asks.bits() == sources;
        (known && !(area && how == How::Stream)).then_some(asks)
    }

    /// The bits of the sources.
    #[must_use]
    pub fn bits(&self) -> u32 {
        self.sources.iter().fold(0, |bits, kind| bits | *kind as u32)
    }
}

/// Why a capture has no more frames: the numbers of the event `ended`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Reason {
    /// The one picture was sent.
    Done = 0,
    /// The person picked nothing.
    Canceled = 1,
    /// The person was not asked.
    NotNow = 2,
    /// The app may not use `screen.capture`.
    NotAllowed = 3,
    /// The person pressed Stop.
    Stopped = 4,
    /// What was captured is gone.
    Gone = 5,
    /// The app may use `screen.capture` no more.
    TakenBack = 6,
    /// The session was locked or is not in front.
    Away = 7,
    /// The window server could not make the frames.
    Failed = 8,
}

impl Reason {
    const ALL: [Reason; 9] = [
        Reason::Done,
        Reason::Canceled,
        Reason::NotNow,
        Reason::NotAllowed,
        Reason::Stopped,
        Reason::Gone,
        Reason::TakenBack,
        Reason::Away,
        Reason::Failed,
    ];

    /// The reason the number `number` stands for. One of a later version
    /// says no more than that there are no frames.
    #[must_use]
    pub fn of(number: u32) -> Reason {
        Reason::ALL.into_iter().find(|why| *why as u32 == number).unwrap_or(Reason::Failed)
    }
}

/// Whether `text` has the form of a token.
#[must_use]
pub fn is_token(text: &[u8]) -> bool {
    text.len() == TOKEN_CHARS && text.iter().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

/// The numbers of the global's requests and errors.
pub mod object {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `pick`: the stream, the sources, how, the pointer, the
    /// rate, the event's serial.
    pub const PICK: u16 = 1;
    /// The request `restore`: the stream, the token, the pointer, the rate,
    /// the event's serial.
    pub const RESTORE: u16 = 2;
    /// The request `pick_color`: the color, the window's surface, the reason,
    /// the event's serial.
    pub const PICK_COLOR: u16 = 3;
    /// The error `bad_value`.
    pub const BAD_VALUE: u32 = 0;
    /// The error `bad_token`.
    pub const BAD_TOKEN: u32 = 1;
    /// The error `too_many`.
    pub const TOO_MANY: u32 = 2;
    /// The error `bad_text`.
    pub const BAD_TEXT: u32 = 3;
}

/// The numbers of a stream's requests and events, and of its color space.
pub mod stream {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `release`: the frame's number.
    pub const RELEASE: u16 = 1;
    /// The event `chosen`: the kind of source, the token.
    pub const CHOSEN: u16 = 0;
    /// The event `memory`: the memory, its size.
    pub const MEMORY: u16 = 1;
    /// The event `changed`: x, y, width, height.
    pub const CHANGED: u16 = 2;
    /// The event `pointer`: x, y, whether it shows.
    pub const POINTER: u16 = 3;
    /// The event `frame`: its number, its offset, width, height, stride, the
    /// halves of its time, its color space.
    pub const FRAME: u16 = 4;
    /// The event `ended`: the reason.
    pub const ENDED: u16 = 5;
    /// The color space sRGB.
    pub const SRGB: u32 = 0;
}

/// The numbers of a color's requests and events.
pub mod color {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The event `color`: the color as 0xRRGGBB.
    pub const COLOR: u16 = 0;
    /// The event `ended`: the reason.
    pub const ENDED: u16 = 1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-capture-v1.xml");

    #[test]
    fn the_tables_are_the_xml() {
        let asks = [
            ("error.bad_value", object::BAD_VALUE),
            ("error.bad_token", object::BAD_TOKEN),
            ("error.too_many", object::TOO_MANY),
            ("error.bad_text", object::BAD_TEXT),
            ("sources.screen", Kind::Screen as u32),
            ("sources.window", Kind::Window as u32),
            ("sources.area", Kind::Area as u32),
            ("how.picture", How::Picture as u32),
            ("how.stream", How::Stream as u32),
            ("pointer.drawn", Pointer::Drawn as u32),
            ("pointer.hidden", Pointer::Hidden as u32),
            ("pointer.beside", Pointer::Beside as u32),
        ];
        let hears = [
            ("color.srgb", stream::SRGB),
            ("reason.done", Reason::Done as u32),
            ("reason.canceled", Reason::Canceled as u32),
            ("reason.not_now", Reason::NotNow as u32),
            ("reason.not_allowed", Reason::NotAllowed as u32),
            ("reason.stopped", Reason::Stopped as u32),
            ("reason.gone", Reason::Gone as u32),
            ("reason.taken_back", Reason::TakenBack as u32),
            ("reason.away", Reason::Away as u32),
            ("reason.failed", Reason::Failed as u32),
        ];
        let written = vec![
            xml::written(&CAPTURE, &asks),
            xml::written(&STREAM, &hears),
            xml::written(&COLOR, &[]),
        ];
        assert_eq!(written, xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let name = |place: u16, of: &[MessageDesc]| of[usize::from(place)].name;
        assert_eq!(name(object::DESTROY, CAPTURE.requests), "destroy");
        assert_eq!(name(object::PICK, CAPTURE.requests), "pick");
        assert_eq!(name(object::RESTORE, CAPTURE.requests), "restore");
        assert_eq!(name(object::PICK_COLOR, CAPTURE.requests), "pick_color");
        assert_eq!(name(color::DESTROY, COLOR.requests), "destroy");
        assert_eq!(name(color::COLOR, COLOR.events), "color");
        assert_eq!(name(color::ENDED, COLOR.events), "ended");
        assert_eq!(name(stream::DESTROY, STREAM.requests), "destroy");
        assert_eq!(name(stream::RELEASE, STREAM.requests), "release");
        assert_eq!(name(stream::CHOSEN, STREAM.events), "chosen");
        assert_eq!(name(stream::MEMORY, STREAM.events), "memory");
        assert_eq!(name(stream::CHANGED, STREAM.events), "changed");
        assert_eq!(name(stream::POINTER, STREAM.events), "pointer");
        assert_eq!(name(stream::FRAME, STREAM.events), "frame");
        assert_eq!(name(stream::ENDED, STREAM.events), "ended");
    }

    #[test]
    fn numbers_that_the_protocol_does_not_name_ask_for_nothing() {
        // No source, one of a later version, an area that is streamed, and
        // a way and a pointer that there are not.
        for bad in [[0, 1, 0, 0], [8, 1, 0, 0], [3 | 8, 1, 0, 0], [4, 1, 0, 0], [7, 1, 0, 0]] {
            assert_eq!(Asks::of(bad), None, "{bad:?}");
        }
        assert_eq!(Asks::of([1, 2, 0, 0]), None);
        assert_eq!(Asks::of([1, 1, 3, 0]), None);
        let asks = Asks::of([7, 0, 2, 10_000]).unwrap();
        assert_eq!((asks.bits(), asks.max_rate), (7, RATE_MOST));
        assert_eq!((asks.how, asks.pointer), (How::Picture, Pointer::Beside));
    }

    #[test]
    fn a_reason_reads_as_what_it_was_and_a_later_one_as_failed() {
        for why in Reason::ALL {
            assert_eq!(Reason::of(why as u32), why);
        }
        assert_eq!(Reason::of(99), Reason::Failed);
        assert_eq!((Kind::of(2), Kind::of(3)), (Some(Kind::Window), None));
    }

    #[test]
    fn a_token_is_as_many_small_hexadecimal_digits() {
        let token = "0123456789abcdef".repeat(4);
        assert!(is_token(token.as_bytes()));
        for bad in [&token[1..], &token.to_uppercase(), &format!("{token}0"), ""] {
            assert!(!is_token(bad.as_bytes()), "{bad}");
        }
    }

    #[test]
    fn the_xml_says_the_bounds() {
        assert!(XML.contains(&format!("more than {RATE_MOST} are {RATE_MOST}")));
        assert!(XML.contains("most two are with the program"));
        assert_eq!(FRAMES, 2);
        assert_eq!(XML.matches(&format!("{REASON_MOST} bytes")).count(), 2);
    }
}
