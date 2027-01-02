// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_global_shortcuts_v1`: the shortcuts a program proposes for
//! its commands that work while another program is in front, which the
//! window server keeps the keys of (ADR 1087), and the commands that the
//! person runs by a button in Settings (ADR 1273)
//! (`protocols/dukovo-global-shortcuts-v1.xml`).

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

/// How many bytes a command's ID has at the most.
pub const COMMAND_MOST: usize = 128;

/// How many bytes the label of a command has at the most.
pub const LABEL_MOST: usize = 200;

/// How many bytes a key has at the most.
pub const KEY_MOST: usize = 64;

/// How many commands a program may propose a shortcut for.
pub const COMMANDS_MOST: usize = 32;

const fn event(name: &'static str, signature: &'static [ArgumentType], since: u32) -> MessageDesc {
    MessageDesc {
        name,
        signature,
        since,
        is_destructor: false,
        child_interface: None,
        arg_interfaces: &[],
    }
}

/// `dukovo_global_shortcuts_v1`: the global a program binds to propose
/// its shortcuts.
pub static GLOBAL_SHORTCUTS: Interface = Interface {
    name: "dukovo_global_shortcuts_v1",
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
        MessageDesc {
            name: "propose",
            signature: &[
                ArgumentType::Str(AllowNull::No),
                ArgumentType::Str(AllowNull::No),
                ArgumentType::Str(AllowNull::No),
            ],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
    ],
    events: &[
        event("accepted", &[ArgumentType::Str(AllowNull::No), ArgumentType::Str(AllowNull::No)], 1),
        event("changed", &[ArgumentType::Str(AllowNull::No), ArgumentType::Str(AllowNull::No)], 1),
        event("refused", &[ArgumentType::Str(AllowNull::No), ArgumentType::Uint], 1),
        event("pressed", &[ArgumentType::Str(AllowNull::No)], 1),
        event("released", &[ArgumentType::Str(AllowNull::No)], 1),
        event("run", &[ArgumentType::Str(AllowNull::No)], object::RUN_SINCE),
    ],
    c_ptr: None,
};

/// Why a command has no shortcut: the reasons of the event `refused`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Reason {
    /// The key is not one chord that names a key.
    InvalidKey = 0,
    /// The key has no Ctrl, Alt or Super: it is typed with.
    Types = 1,
    /// The window server or the desktop keeps the key.
    Kept = 2,
    /// Another program holds the key.
    Taken = 3,
    /// The person did not allow a shortcut for the command.
    Declined = 4,
    /// The program is not a bundle's, so no answer can be kept for it.
    NoApp = 5,
}

impl Reason {
    /// The reason the number `number` stands for. A number of a later
    /// version is the person's refusal, the one reason that says
    /// nothing of the key.
    pub fn of(number: u32) -> Reason {
        match number {
            0 => Reason::InvalidKey,
            1 => Reason::Types,
            2 => Reason::Kept,
            3 => Reason::Taken,
            5 => Reason::NoApp,
            _ => Reason::Declined,
        }
    }
}

/// The numbers of the object's requests, events and errors.
pub mod object {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `propose`: the command's ID, its label, the key.
    pub const PROPOSE: u16 = 1;
    /// The event `accepted`: the command's ID, the key.
    pub const ACCEPTED: u16 = 0;
    /// The event `changed`: the command's ID, the key.
    pub const CHANGED: u16 = 1;
    /// The event `refused`: the command's ID, the reason.
    pub const REFUSED: u16 = 2;
    /// The event `pressed`: the command's ID.
    pub const PRESSED: u16 = 3;
    /// The event `released`: the command's ID.
    pub const RELEASED: u16 = 4;
    /// The event `run`: the command's ID.
    pub const RUN: u16 = 5;
    /// The version that `run` came with.
    pub const RUN_SINCE: u32 = 2;
    /// The error `bad_text`.
    pub const BAD_TEXT: u32 = 0;
    /// The error `too_many`.
    pub const TOO_MANY: u32 = 1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-global-shortcuts-v1.xml");

    #[test]
    fn the_table_is_the_xml() {
        let entries = [
            ("error.bad_text", object::BAD_TEXT),
            ("error.too_many", object::TOO_MANY),
            ("reason.invalid_key", Reason::InvalidKey as u32),
            ("reason.types", Reason::Types as u32),
            ("reason.kept", Reason::Kept as u32),
            ("reason.taken", Reason::Taken as u32),
            ("reason.declined", Reason::Declined as u32),
            ("reason.no_app", Reason::NoApp as u32),
        ];
        assert_eq!(vec![xml::written(&GLOBAL_SHORTCUTS, &entries)], xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let requests = [(object::DESTROY, "destroy"), (object::PROPOSE, "propose")];
        for (place, name) in requests {
            assert_eq!(GLOBAL_SHORTCUTS.requests[usize::from(place)].name, name);
        }
        let events = [
            (object::ACCEPTED, "accepted"),
            (object::CHANGED, "changed"),
            (object::REFUSED, "refused"),
            (object::PRESSED, "pressed"),
            (object::RELEASED, "released"),
            (object::RUN, "run"),
        ];
        for (place, name) in events {
            assert_eq!(GLOBAL_SHORTCUTS.events[usize::from(place)].name, name);
        }
    }

    #[test]
    fn a_reason_is_read_from_its_number_and_a_later_one_is_a_refusal() {
        for reason in
            [Reason::InvalidKey, Reason::Types, Reason::Kept, Reason::Taken, Reason::NoApp]
        {
            assert_eq!(Reason::of(reason as u32), reason);
        }
        assert_eq!(Reason::of(Reason::Declined as u32), Reason::Declined);
        assert_eq!(Reason::of(99), Reason::Declined);
    }

    #[test]
    fn the_xml_says_how_long_each_text_may_be() {
        assert!(XML.contains(&format!("command has at most {COMMAND_MOST} bytes")));
        assert!(XML.contains(&format!("label at most {LABEL_MOST} bytes")));
        assert!(XML.contains(&format!("key at most {KEY_MOST} bytes")));
        assert!(XML.contains(&format!("for more than {COMMANDS_MOST} commands")));
    }
}
