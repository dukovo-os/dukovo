// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_reader_v1`: the desktop's screen reader and the window
//! server (ADRs 0881 and 1020, `protocols/dukovo-reader-v1.xml`). The
//! window server offers the global on the reader's own connection
//! alone.

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

/// A message of `signature` that makes and ends nothing.
const fn message(name: &'static str, signature: &'static [ArgumentType]) -> MessageDesc {
    since(1, name, signature)
}

/// A message of `signature` that came with the version `version`.
const fn since(
    version: u32,
    name: &'static str,
    signature: &'static [ArgumentType],
) -> MessageDesc {
    MessageDesc {
        name,
        signature,
        since: version,
        is_destructor: false,
        child_interface: None,
        arg_interfaces: &[],
    }
}

/// `dukovo_reader_v1`: the reader's side of the desktop.
pub static READER: Interface = Interface {
    name: "dukovo_reader_v1",
    version: 2,
    requests: &[
        MessageDesc {
            name: "destroy",
            signature: &[],
            since: 1,
            is_destructor: true,
            child_interface: None,
            arg_interfaces: &[],
        },
        message("read", &[ArgumentType::Uint; 2]),
        message("say", &[ArgumentType::Str(AllowNull::No), ArgumentType::Uint]),
        message("stop", &[]),
        message("rate", &[ArgumentType::Uint]),
        message("screen", &[ArgumentType::Uint; 4]),
        message("row", &[ArgumentType::Str(AllowNull::No)]),
        message("act", &[ArgumentType::Uint; 3]),
        message(
            "mark",
            &[
                ArgumentType::Uint,
                ArgumentType::Int,
                ArgumentType::Int,
                ArgumentType::Int,
                ArgumentType::Int,
            ],
        ),
        message("no_mark", &[]),
        since(
            2,
            "act_on",
            &[
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Str(AllowNull::No),
            ],
        ),
    ],
    events: &[
        message(
            "window",
            &[
                ArgumentType::Uint,
                ArgumentType::Str(AllowNull::No),
                ArgumentType::Str(AllowNull::No),
                ArgumentType::Uint,
            ],
        ),
        message("window_gone", &[ArgumentType::Uint]),
        message("keyboard", &[ArgumentType::Uint]),
        message(
            "tree",
            &[ArgumentType::Uint, ArgumentType::Fd, ArgumentType::Uint, ArgumentType::Uint],
        ),
        message("key", &[ArgumentType::Uint; 2]),
        message("typed", &[ArgumentType::Uint]),
        message("front", &[ArgumentType::Uint]),
        since(2, "speaks", &[ArgumentType::Uint; 2]),
        since(2, "tree_part", &[ArgumentType::Uint, ArgumentType::Fd, ArgumentType::Uint]),
    ],
    c_ptr: None,
};

/// The numbers of the reader's requests.
pub mod request {
    /// `destroy`.
    pub const DESTROY: u16 = 0;
    /// `read`: window, serial.
    pub const READ: u16 = 1;
    /// `say`: text, how.
    pub const SAY: u16 = 2;
    /// `stop`.
    pub const STOP: u16 = 3;
    /// `rate`: up.
    pub const RATE: u16 = 4;
    /// `screen`: columns, rows, x, y.
    pub const SCREEN: u16 = 5;
    /// `row`: text.
    pub const ROW: u16 = 6;
    /// `act`: window, node, action.
    pub const ACT: u16 = 7;
    /// `mark`: window, x, y, width, height.
    pub const MARK: u16 = 8;
    /// `no_mark`.
    pub const NO_MARK: u16 = 9;
    /// `act_on`, of version 2: window, node, action, argument.
    pub const ACT_ON: u16 = 10;
}

/// The numbers of the reader's events.
pub mod event {
    /// `window`: id, title, program, kind.
    pub const WINDOW: u16 = 0;
    /// `window_gone`: id.
    pub const WINDOW_GONE: u16 = 1;
    /// `keyboard`: id.
    pub const KEYBOARD: u16 = 2;
    /// `tree`: window, the file, its size, serial.
    pub const TREE: u16 = 3;
    /// `key`: code, held.
    pub const KEY: u16 = 4;
    /// `typed`: what.
    pub const TYPED: u16 = 5;
    /// `front`: yes.
    pub const FRONT: u16 = 6;
    /// `speaks`, of version 2: window, version.
    pub const SPEAKS: u16 = 7;
    /// `tree_part`, of version 2: window, the file, its size.
    pub const TREE_PART: u16 = 8;
}

/// The version of the reader's object that has `act_on`, `speaks` and
/// `tree_part`.
pub const PARTS_SINCE: u32 = 2;

/// The window the window server's own things are named by.
pub const OWN: u32 = 0;

/// The bit of the `key` event's `held` that says Shift is held.
pub const HELD_SHIFT: u32 = 1;

/// How the `say` request has words said: after what is still to be
/// said.
pub const HOW_AFTER: u32 = 0;
/// How the `say` request has words said: at once.
pub const HOW_NOW: u32 = 1;

/// Whose a window is, as the `window` event says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// A program of the person's own.
    #[default]
    Own = 0,
    /// A bundle's program in its sandbox.
    App = 1,
    /// An administrator's program in a person's desktop.
    Elevated = 2,
}

impl Kind {
    /// The kind `value` names. One this version does not name is read
    /// as the person's own.
    pub const fn of(value: u32) -> Kind {
        match value {
            1 => Kind::App,
            2 => Kind::Elevated,
            _ => Kind::Own,
        }
    }
}

/// What a key that went to a program may have done, as the `typed`
/// event says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    /// Ctrl alone: stop speaking.
    Stop = 0,
    /// Any other key.
    Other = 1,
    /// A key that moves the cursor along its line.
    Character = 2,
    /// A key that moves the cursor to another line.
    Line = 3,
}

impl Typed {
    /// What `value` names in a `typed` event, if any.
    pub const fn of(value: u32) -> Option<Typed> {
        match value {
            0 => Some(Typed::Stop),
            1 => Some(Typed::Other),
            2 => Some(Typed::Character),
            3 => Some(Typed::Line),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-reader-v1.xml");

    #[test]
    fn the_table_is_the_xml() {
        let entries = [
            ("kind.own", Kind::Own as u32),
            ("kind.app", Kind::App as u32),
            ("kind.elevated", Kind::Elevated as u32),
            ("how.after", HOW_AFTER),
            ("how.now", HOW_NOW),
            ("typed.stop", Typed::Stop as u32),
            ("typed.other", Typed::Other as u32),
            ("typed.character", Typed::Character as u32),
            ("typed.line", Typed::Line as u32),
            ("held.shift", HELD_SHIFT),
        ];
        assert_eq!(vec![xml::written(&READER, &entries)], xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let requests = [
            (request::DESTROY, "destroy"),
            (request::READ, "read"),
            (request::SAY, "say"),
            (request::STOP, "stop"),
            (request::RATE, "rate"),
            (request::SCREEN, "screen"),
            (request::ROW, "row"),
            (request::ACT, "act"),
            (request::MARK, "mark"),
            (request::NO_MARK, "no_mark"),
            (request::ACT_ON, "act_on"),
        ];
        for (number, name) in requests {
            assert_eq!(READER.requests[usize::from(number)].name, name);
        }
        assert_eq!(READER.requests.len(), requests.len());
        let events = [
            (event::WINDOW, "window"),
            (event::WINDOW_GONE, "window_gone"),
            (event::KEYBOARD, "keyboard"),
            (event::TREE, "tree"),
            (event::KEY, "key"),
            (event::TYPED, "typed"),
            (event::FRONT, "front"),
            (event::SPEAKS, "speaks"),
            (event::TREE_PART, "tree_part"),
        ];
        for (number, name) in events {
            assert_eq!(READER.events[usize::from(number)].name, name);
        }
        assert_eq!(READER.events.len(), events.len());
    }

    #[test]
    fn kinds_and_keys_are_read_from_their_values() {
        for kind in [Kind::Own, Kind::App, Kind::Elevated] {
            assert_eq!(Kind::of(kind as u32), kind);
        }
        assert_eq!(Kind::of(9), Kind::Own);
        for typed in [Typed::Stop, Typed::Other, Typed::Character, Typed::Line] {
            assert_eq!(Typed::of(typed as u32), Some(typed));
        }
        assert_eq!(Typed::of(4), None);
    }
}
