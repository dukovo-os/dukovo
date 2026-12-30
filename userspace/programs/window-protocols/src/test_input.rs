// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_test_input_v1`: input and the list of windows for tests,
//! which only the window server of a test image offers (ADR 1039,
//! `protocols/dukovo-test-input-v1.xml`).

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

/// How many bytes an app ID or a title of an event has at the most, so
/// that an event fits the 4096 bytes a Wayland message may have.
pub const TEXT_MOST: usize = 512;

/// How many bytes of a tree one `tree_part` event carries at the most,
/// so that an event fits the 4096 bytes a Wayland message may have.
pub const PART_MOST: usize = 2048;

/// The version that adds the window's tree.
pub const TREE_SINCE: u32 = 2;

/// The version that adds text input: what an input method sends, and
/// what the window's text input holds.
pub const TEXT_INPUT_SINCE: u32 = 3;

/// The version that adds the machine's power.
pub const POWER_SINCE: u32 = 4;

/// The version that adds two fingers on a touchpad, and a test that wants
/// no trees.
pub const FINGERS_SINCE: u32 = 5;

/// The version that adds how the screens' frames came.
pub const FRAMES_SINCE: u32 = 6;

/// The version that sends a window's tree in a file.
pub const TREE_FILE_SINCE: u32 = 7;

/// The version that adds a mouse's own motion.
pub const MOUSE_SINCE: u32 = 8;

/// The farthest one `fingers` request scrolls along an axis, either
/// way, in logical pixels: more than any screen is wide.
pub const FINGERS_MOST: i32 = 10_000;

/// The most counts one `mouse` request moves along an axis, either way:
/// what a mouse can put in one report.
pub const COUNTS_MOST: i32 = 32_767;

/// A message of `signature` that makes and ends nothing, since the
/// version `since`.
const fn message_since(
    name: &'static str,
    since: u32,
    signature: &'static [ArgumentType],
) -> MessageDesc {
    MessageDesc {
        name,
        signature,
        since,
        is_destructor: false,
        child_interface: None,
        arg_interfaces: &[],
    }
}

/// A message of version 1.
const fn message(name: &'static str, signature: &'static [ArgumentType]) -> MessageDesc {
    message_since(name, 1, signature)
}

/// `dukovo_test_input_v1`: the global a test program binds.
pub static TEST_INPUT: Interface = Interface {
    name: "dukovo_test_input_v1",
    version: MOUSE_SINCE,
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
        message_since("tree", TREE_SINCE, &[ArgumentType::Uint]),
        message_since(
            "compose",
            TEXT_INPUT_SINCE,
            &[ArgumentType::Str(AllowNull::No), ArgumentType::Int, ArgumentType::Int],
        ),
        message_since("commit", TEXT_INPUT_SINCE, &[ArgumentType::Str(AllowNull::No)]),
        message_since("delete_around", TEXT_INPUT_SINCE, &[ArgumentType::Uint, ArgumentType::Uint]),
        message_since("power", POWER_SINCE, &[ArgumentType::Uint, ArgumentType::Uint]),
        message_since("fingers", FINGERS_SINCE, &[ArgumentType::Fixed, ArgumentType::Fixed]),
        message_since("trees", FINGERS_SINCE, &[ArgumentType::Uint]),
        message_since("frames", FRAMES_SINCE, &[]),
        message_since("mouse", MOUSE_SINCE, &[ArgumentType::Int, ArgumentType::Int]),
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
        message_since(
            "tree_part",
            TREE_SINCE,
            &[ArgumentType::Uint, ArgumentType::Str(AllowNull::No)],
        ),
        message_since(
            "tree",
            TREE_SINCE,
            &[ArgumentType::Uint, ArgumentType::Uint, ArgumentType::Int, ArgumentType::Int],
        ),
        message_since(
            "text_input_state",
            TEXT_INPUT_SINCE,
            &[
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Str(AllowNull::No),
                ArgumentType::Int,
            ],
        ),
        message_since(
            "frames",
            FRAMES_SINCE,
            &[ArgumentType::Uint, ArgumentType::Uint, ArgumentType::Uint],
        ),
        message_since(
            "tree_file",
            TREE_FILE_SINCE,
            &[ArgumentType::Uint, ArgumentType::Fd, ArgumentType::Uint],
        ),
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
    /// The request `tree`: the number of the window.
    pub const TREE: u16 = 6;
    /// The request `compose`: the text, then where the cursor starts
    /// and ends in it, in bytes.
    pub const COMPOSE: u16 = 7;
    /// The request `commit`: the text.
    pub const COMMIT: u16 = 8;
    /// The request `delete_around`: the bytes before the cursor, then
    /// the bytes after it.
    pub const DELETE_AROUND: u16 = 9;
    /// The request `power`: 1 on the battery and 0 on mains, then 1 to
    /// save power and 0 not to.
    pub const POWER: u16 = 10;
    /// The request `fingers`: the distance right, then down, in
    /// logical pixels.
    pub const FINGERS: u16 = 11;
    /// The request `trees`: 1 to want the windows' trees and 0 not to.
    pub const TREES: u16 = 12;
    /// The request `frames`.
    pub const FRAMES: u16 = 13;
    /// The request `mouse`: the counts right, then down.
    pub const MOUSE: u16 = 14;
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
    /// The event `tree_part`: the window's number, a piece of its tree.
    pub const TREE_PART: u16 = 4;
    /// The event `tree`: the window's number, 1 if its tree was sent
    /// before, in parts or a file, or 0 if it has none, and the place of
    /// the window's geometry on the desktop, x then y.
    pub const TREE: u16 = 5;
    /// The event `text_input_state`: 1 if the window with the keyboard
    /// has a text input enabled, else 0; its content purpose, its
    /// content hints, the text around the cursor and the cursor's
    /// place in it, in bytes.
    pub const TEXT_INPUT_STATE: u16 = 6;
    /// The event `frames`: how many were drawn, how many of them were
    /// late, and how long the longest took to draw, in microseconds.
    pub const FRAMES: u16 = 7;
    /// The event `tree_file`: the window's number, the file that holds its
    /// tree, and how many bytes of it the tree is.
    pub const TREE_FILE: u16 = 8;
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
            (request::TREE, "tree"),
            (request::COMPOSE, "compose"),
            (request::COMMIT, "commit"),
            (request::DELETE_AROUND, "delete_around"),
            (request::POWER, "power"),
            (request::FINGERS, "fingers"),
            (request::TREES, "trees"),
            (request::FRAMES, "frames"),
            (request::MOUSE, "mouse"),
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
            (event::TREE_PART, "tree_part"),
            (event::TREE, "tree"),
            (event::TEXT_INPUT_STATE, "text_input_state"),
            (event::FRAMES, "frames"),
            (event::TREE_FILE, "tree_file"),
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
    fn the_xml_says_how_far_the_fingers_and_a_mouse_may_go() {
        let words = XML.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains(&format!("more than {FINGERS_MOST} logical pixels")));
        assert!(words.contains(&format!("more than {COUNTS_MOST} counts")));
    }

    #[test]
    fn each_message_is_of_the_version_that_added_it() {
        assert_eq!(TEST_INPUT.version, MOUSE_SINCE);
        let since = |messages: &[MessageDesc]| messages.iter().map(|m| m.since).collect::<Vec<_>>();
        assert_eq!(since(TEST_INPUT.requests), [1, 1, 1, 1, 1, 1, 2, 3, 3, 3, 4, 5, 5, 6, 8]);
        assert_eq!(since(TEST_INPUT.events), [1, 1, 1, 1, 2, 2, 3, 6, 7]);
    }

    #[test]
    fn a_text_input_state_fits_a_message() {
        // The event's header, the three numbers, the string's length,
        // its bytes and the zero that ends them, padded to four, and the
        // cursor.
        assert!(8 + 3 * 4 + 4 + (TEXT_MOST + 1).next_multiple_of(4) + 4 <= 4096);
    }

    #[test]
    fn a_part_of_a_tree_fits_a_message() {
        // The event's header, the number and the string's length, its
        // bytes and the zero that ends them, padded to four.
        assert!(8 + 4 + 4 + (PART_MOST + 1).next_multiple_of(4) <= 4096);
    }

    #[test]
    fn an_axis_that_is_neither_is_none() {
        assert_eq!(Axis::of(0), Some(Axis::Vertical));
        assert_eq!(Axis::of(1), Some(Axis::Horizontal));
        assert_eq!(Axis::of(2), None);
    }
}
