// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_launchers_v1`: the launchers that an app adds to the menus while
//! it runs, beside those its manifest declares, each of which the window
//! server asks the person about (ADR 1408,
//! `protocols/dukovo-launchers-v1.xml`).

use std::ops::RangeInclusive;

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

/// How many bytes an ID has at the most.
pub const ID_MOST: usize = 64;

/// How many bytes a name and a summary have at the most.
pub const TEXT_MOST: usize = 1024;

/// How many pixels a picture has on a side.
pub const SIDES: RangeInclusive<u32> = 32..=256;

const STRING: ArgumentType = ArgumentType::Str(AllowNull::No);

const fn message(
    name: &'static str,
    signature: &'static [ArgumentType],
    is_destructor: bool,
) -> MessageDesc {
    MessageDesc {
        name,
        signature,
        since: 1,
        is_destructor,
        child_interface: None,
        arg_interfaces: &[],
    }
}

/// `dukovo_launchers_v1`: the global a program binds to add launchers.
pub static LAUNCHERS: Interface = Interface {
    name: "dukovo_launchers_v1",
    version: 1,
    requests: &[
        message("destroy", &[], true),
        message("add", &[STRING, STRING, STRING, ArgumentType::Fd, ArgumentType::Uint], false),
        message("remove", &[STRING], false),
        message("let_go", &[STRING], false),
    ],
    events: &[
        message("listed", &[STRING], false),
        message("ready", &[], false),
        message("added", &[STRING], false),
        message("refused", &[STRING, ArgumentType::Uint], false),
        message("removed", &[STRING], false),
    ],
    c_ptr: None,
};

/// Why a launcher is not added, changed or removed: the reasons of the event
/// `refused`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Reason {
    /// The person did not allow it, or the app has to wait before it asks
    /// again.
    Declined = 0,
    /// The program is not a bundle's, or its manifest has no
    /// `entries.added_launchers`.
    NotDeclared = 1,
    /// The app has as many as it may, or as many wait for the person, or it
    /// has as many objects as it may.
    Full = 2,
    /// The system could not do it.
    Failed = 3,
}

impl Reason {
    /// The reason the number `number` stands for. A number of a later
    /// version is a failure, the one reason that says nothing of the
    /// person or the app.
    pub fn of(number: u32) -> Reason {
        match number {
            0 => Reason::Declined,
            1 => Reason::NotDeclared,
            2 => Reason::Full,
            _ => Reason::Failed,
        }
    }
}

/// The numbers of the object's requests, events and errors.
pub mod object {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `add`: the launcher's ID, its name, its summary, the
    /// file of its picture, how many pixels that has on a side.
    pub const ADD: u16 = 1;
    /// The request `remove`: the launcher's ID.
    pub const REMOVE: u16 = 2;
    /// The request `let_go`: the launcher's ID.
    pub const LET_GO: u16 = 3;
    /// The event `listed`: the launcher's ID.
    pub const LISTED: u16 = 0;
    /// The event `ready`.
    pub const READY: u16 = 1;
    /// The event `added`: the launcher's ID.
    pub const ADDED: u16 = 2;
    /// The event `refused`: the launcher's ID, the reason.
    pub const REFUSED: u16 = 3;
    /// The event `removed`: the launcher's ID.
    pub const REMOVED: u16 = 4;
    /// The error `bad_text`.
    pub const BAD_TEXT: u32 = 0;
    /// The error `bad_picture`.
    pub const BAD_PICTURE: u32 = 1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-launchers-v1.xml");

    #[test]
    fn the_table_is_the_xml() {
        let entries = [
            ("error.bad_text", object::BAD_TEXT),
            ("error.bad_picture", object::BAD_PICTURE),
            ("reason.declined", Reason::Declined as u32),
            ("reason.not_declared", Reason::NotDeclared as u32),
            ("reason.full", Reason::Full as u32),
            ("reason.failed", Reason::Failed as u32),
        ];
        assert_eq!(vec![xml::written(&LAUNCHERS, &entries)], xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let requests = [
            (object::DESTROY, "destroy"),
            (object::ADD, "add"),
            (object::REMOVE, "remove"),
            (object::LET_GO, "let_go"),
        ];
        for (place, name) in requests {
            assert_eq!(LAUNCHERS.requests[usize::from(place)].name, name);
        }
        let events = [
            (object::LISTED, "listed"),
            (object::READY, "ready"),
            (object::ADDED, "added"),
            (object::REFUSED, "refused"),
            (object::REMOVED, "removed"),
        ];
        for (place, name) in events {
            assert_eq!(LAUNCHERS.events[usize::from(place)].name, name);
        }
    }

    #[test]
    fn a_reason_is_read_from_its_number_and_a_later_one_is_a_failure() {
        for reason in [Reason::Declined, Reason::NotDeclared, Reason::Full, Reason::Failed] {
            assert_eq!(Reason::of(reason as u32), reason);
        }
        assert_eq!(Reason::of(99), Reason::Failed);
    }

    #[test]
    fn the_xml_says_how_long_each_text_and_how_large_a_picture_may_be() {
        let words = XML.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains(&format!("has at most {ID_MOST} characters")));
        assert!(words.contains(&format!("UTF-8 of at most {TEXT_MOST} bytes")));
        let (least, most) = (SIDES.start(), SIDES.end());
        assert!(words.contains(&format!("from {least} to {most} pixels on a side")));
    }
}
