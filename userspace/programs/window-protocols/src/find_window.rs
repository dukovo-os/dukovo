// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_find_window_v1`: whether a process has a window the person can
//! be shown, and showing it (`protocols/dukovo-find-window-v1.xml`, ADR
//! 1239).

use wayland_backend::protocol::{ArgumentType, Interface, MessageDesc};

/// `dukovo_find_window_v1`: the global that the person's own programs bind.
pub static FIND_WINDOW: Interface = Interface {
    name: "dukovo_find_window_v1",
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
        MessageDesc {
            name: "find",
            signature: &[ArgumentType::Uint, ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "show",
            signature: &[ArgumentType::Uint, ArgumentType::Uint, ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
    ],
    events: &[MessageDesc {
        name: "found",
        signature: &[ArgumentType::Uint, ArgumentType::Uint, ArgumentType::Uint],
        since: 1,
        is_destructor: false,
        child_interface: None,
        arg_interfaces: &[],
    }],
    c_ptr: None,
};

/// The numbers of the object's requests and its event. The number of a
/// process is sent as its high half and its low one.
pub mod object {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `find`: the process.
    pub const FIND: u16 = 1;
    /// The request `show`: the process, and the serial of the event by
    /// which the person asked.
    pub const SHOW: u16 = 2;

    /// The event `found`: the process, and whether it has a window.
    pub const FOUND: u16 = 0;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-find-window-v1.xml");

    #[test]
    fn the_table_is_the_xml() {
        assert_eq!(vec![xml::written(&FIND_WINDOW, &[])], xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let requests =
            [(object::DESTROY, "destroy"), (object::FIND, "find"), (object::SHOW, "show")];
        for (place, name) in requests {
            assert_eq!(FIND_WINDOW.requests[usize::from(place)].name, name);
        }
        assert_eq!(FIND_WINDOW.events[usize::from(object::FOUND)].name, "found");
    }
}
