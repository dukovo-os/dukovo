// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_test_input_v1`: input and the list of windows for tests,
//! which only the window server of a test image offers (ADR 1039,
//! `protocols/dukovo-test-input-v1.xml`).

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

/// How many bytes an app ID or a title of an event has at the most, so
/// that an event fits the 4096 bytes a Wayland message may have.
pub const TEXT_MOST: usize = 512;

/// A message of `signature` that makes and ends nothing.
const fn message(name: &'static str, signature: &'static [ArgumentType]) -> MessageDesc {
    MessageDesc {
        name,
        signature,
        since: 1,
        is_destructor: false,
        child_interface: None,
        arg_interfaces: &[],
    }
}

/// `dukovo_test_input_v1`: the global a test program binds.
pub static TEST_INPUT: Interface = Interface {
    name: "dukovo_test_input_v1",
    version: 1,
    requests: &[
        MessageDesc {
            name: "destroy",
            signature: &[],
            since: 1,
            is_destructor: true,
            child_interface: None,
            arg_interfaces: &[],
        },
        message("key", &[ArgumentType::Uint, ArgumentType::Uint]),
        message("type_text", &[ArgumentType::Str(AllowNull::No)]),
        message("pointer_to", &[ArgumentType::Fixed, ArgumentType::Fixed]),
        message("button", &[ArgumentType::Uint, ArgumentType::Uint]),
        message("scroll", &[ArgumentType::Uint, ArgumentType::Int]),
    ],
    events: &[
        message(
            "window",
            &[
                ArgumentType::Uint,
                ArgumentType::Str(AllowNull::No),
                ArgumentType::Str(AllowNull::No),
            ],
        ),
        message("closed", &[ArgumentType::Uint]),
        message("active", &[ArgumentType::Uint]),
        message("done", &[]),
    ],
    c_ptr: None,
};

/// The numbers of the object's requests and errors.
pub mod request {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `key`: the code, then 1 for down and 0 for up.
    pub const KEY: u16 = 1;
    /// The request `type_text`: the text.
    pub const TYPE_TEXT: u16 = 2;
    /// The request `pointer_to`: x, then y, in logical pixels.
    pub const POINTER_TO: u16 = 3;
    /// The request `button`: the code, then 1 for down and 0 for up.
    pub const BUTTON: u16 = 4;
    /// The request `scroll`: the axis, then the clicks.
    pub const SCROLL: u16 = 5;
    /// The error `untypable`.
    pub const UNTYPABLE: u32 = 0;
    /// The error `bad_axis`.
    pub const BAD_AXIS: u32 = 1;
    /// The error `invalid`.
    pub const INVALID: u32 = 2;
}

/// The numbers of the object's events.
pub mod event {
    /// The event `window`: number, app ID, title.
    pub const WINDOW: u16 = 0;
    /// The event `closed`: number.
    pub const CLOSED: u16 = 1;
    /// The event `active`: number, or 0 for none.
    pub const ACTIVE: u16 = 2;
    /// The event `done`.
    pub const DONE: u16 = 3;
}

/// Which wheel a `scroll` request turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// The wheel that scrolls up and down.
    Vertical = 0,
    /// The wheel that scrolls left and right.
    Horizontal = 1,
}

impl Axis {
    /// The axis `value` names, if it names one.
    pub const fn of(value: u32) -> Option<Axis> {
        match value {
            0 => Some(Axis::Vertical),
            1 => Some(Axis::Horizontal),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-test-input-v1.xml");

    #[test]
    fn the_tables_are_the_xml() {
        let entries = [
            ("error.untypable", request::UNTYPABLE),
            ("error.bad_axis", request::BAD_AXIS),
            ("error.invalid", request::INVALID),
            ("axis.vertical", Axis::Vertical as u32),
            ("axis.horizontal", Axis::Horizontal as u32),
        ];
        assert_eq!(vec![xml::written(&TEST_INPUT, &entries)], xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let requests = [
            (request::DESTROY, "destroy"),
            (request::KEY, "key"),
            (request::TYPE_TEXT, "type_text"),
            (request::POINTER_TO, "pointer_to"),
            (request::BUTTON, "button"),
            (request::SCROLL, "scroll"),
        ];
        assert_eq!(TEST_INPUT.requests.len(), requests.len());
        for (number, name) in requests {
            assert_eq!(TEST_INPUT.requests[usize::from(number)].name, name);
        }
        let events = [
            (event::WINDOW, "window"),
            (event::CLOSED, "closed"),
            (event::ACTIVE, "active"),
            (event::DONE, "done"),
        ];
        assert_eq!(TEST_INPUT.events.len(), events.len());
        for (number, name) in events {
            assert_eq!(TEST_INPUT.events[usize::from(number)].name, name);
        }
    }

    #[test]
    fn the_xml_says_how_long_a_name_may_be() {
        let words = XML.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains(&format!("cut to {TEXT_MOST} bytes")));
    }

    #[test]
    fn an_axis_that_is_neither_is_none() {
        assert_eq!(Axis::of(0), Some(Axis::Vertical));
        assert_eq!(Axis::of(1), Some(Axis::Horizontal));
        assert_eq!(Axis::of(2), None);
    }
}
