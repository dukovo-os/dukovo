// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_pane_terminal_v1`: what the window server and the Terminal in a
//! place of an app's window say to each other (ADR 1476,
//! `protocols/dukovo-pane-terminal-v1.xml`).

use wayland_backend::protocol::ArgumentType::{Fd, Object, Str, Uint};
use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

use crate::XDG_TOPLEVEL;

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

/// `dukovo_pane_terminal_v1`: the global that the Terminal of a pane binds.
pub static PANE_TERMINAL: Interface = Interface {
    name: "dukovo_pane_terminal_v1",
    version: 1,
    requests: &[
        MessageDesc { is_destructor: true, ..message("destroy", &[]) },
        MessageDesc {
            arg_interfaces: &[&XDG_TOPLEVEL],
            ..message("take", &[Object(AllowNull::No)])
        },
        message("no_folder", &[]),
        message("laid", &[Uint, Uint]),
        message("command_ended", &[]),
        message("ends", &[]),
        message("stays", &[]),
    ],
    events: &[
        message("folder", &[Str(AllowNull::No), Fd]),
        message("lay", &[Uint, Str(AllowNull::No), Str(AllowNull::No)]),
        message("left", &[Uint]),
    ],
    c_ptr: None,
};

/// Why a Terminal is in no pane any more: the numbers of the event `left`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Why {
    /// The app let go of it, closed its window or ended.
    Closed = 0,
    /// The person took the permission back.
    NotAllowed = 1,
    /// It was in none already: the person had given it a window of its own
    /// before the app let go or had to. It goes on as it is.
    OwnWindow = 2,
}

impl Why {
    /// The reason the number `number` stands for. One of a later version
    /// says no more than that the app let go.
    pub fn of(number: u32) -> Why {
        let all = [Why::NotAllowed, Why::OwnWindow];
        all.into_iter().find(|why| *why as u32 == number).unwrap_or(Why::Closed)
    }
}

/// The numbers of the object's requests, events and errors.
pub mod object {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `take`: the window.
    pub const TAKE: u16 = 1;
    /// The request `no_folder`.
    pub const NO_FOLDER: u16 = 2;
    /// The request `laid`: the line's number, what became of it
    /// ([`Answer`](crate::terminal_pane::Answer)).
    pub const LAID: u16 = 3;
    /// The request `command_ended`.
    pub const COMMAND_ENDED: u16 = 4;
    /// The request `ends`.
    pub const ENDS: u16 = 5;
    /// The request `stays`.
    pub const STAYS: u16 = 6;
    /// The event `folder`: its path, the folder.
    pub const FOLDER: u16 = 0;
    /// The event `lay`: the line's number, its text, the app's name.
    pub const LAY: u16 = 1;
    /// The event `left`: why.
    pub const LEFT: u16 = 2;
    /// The error `bad_window`.
    pub const BAD_WINDOW: u32 = 0;
    /// The error `bad_answer`.
    pub const BAD_ANSWER: u32 = 1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal_pane::Answer;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-pane-terminal-v1.xml");

    #[test]
    fn the_table_is_the_xml() {
        let entries = [
            ("error.bad_window", object::BAD_WINDOW),
            ("error.bad_answer", object::BAD_ANSWER),
            ("why.closed", Why::Closed as u32),
            ("why.not_allowed", Why::NotAllowed as u32),
            ("why.own_window", Why::OwnWindow as u32),
            ("answer.there", Answer::There as u32),
            ("answer.busy", Answer::Busy as u32),
            ("answer.not_this_line", Answer::NotThisLine as u32),
            ("answer.not_this_shell", Answer::NotThisShell as u32),
        ];
        assert_eq!(vec![xml::written(&PANE_TERMINAL, &entries)], xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let name = |place: u16, of: &[MessageDesc]| of[usize::from(place)].name;
        assert_eq!(name(object::DESTROY, PANE_TERMINAL.requests), "destroy");
        assert_eq!(name(object::TAKE, PANE_TERMINAL.requests), "take");
        assert_eq!(name(object::NO_FOLDER, PANE_TERMINAL.requests), "no_folder");
        assert_eq!(name(object::LAID, PANE_TERMINAL.requests), "laid");
        assert_eq!(name(object::COMMAND_ENDED, PANE_TERMINAL.requests), "command_ended");
        assert_eq!(name(object::ENDS, PANE_TERMINAL.requests), "ends");
        assert_eq!(name(object::STAYS, PANE_TERMINAL.requests), "stays");
        assert_eq!(name(object::FOLDER, PANE_TERMINAL.events), "folder");
        assert_eq!(name(object::LAY, PANE_TERMINAL.events), "lay");
        assert_eq!(name(object::LEFT, PANE_TERMINAL.events), "left");
    }

    #[test]
    fn a_reason_reads_as_what_it_was_and_a_later_one_as_let_go() {
        for why in [Why::Closed, Why::NotAllowed] {
            assert_eq!(Why::of(why as u32), why);
        }
        assert_eq!(Why::of(99), Why::Closed);
    }
}
