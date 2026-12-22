// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_typed_v1`: a terminal's word of which shell an Enter went
//! to, which the window server holds against the keys it read itself
//! (`protocols/dukovo-typed-v1.xml`).

use wayland_backend::protocol::{ArgumentType, Interface, MessageDesc};

/// `dukovo_typed_v1`: the global a terminal the system started binds.
pub static TYPED: Interface = Interface {
    name: "dukovo_typed_v1",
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
            name: "entered",
            signature: &[ArgumentType::Uint, ArgumentType::Uint, ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
    ],
    events: &[],
    c_ptr: None,
};

/// The numbers of the object's requests.
pub mod object {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `entered`: the key event's serial, and the high and
    /// low halves of the pseudo-terminal's file number.
    pub const ENTERED: u16 = 1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-typed-v1.xml");

    #[test]
    fn the_table_is_the_xml() {
        assert_eq!(vec![xml::written(&TYPED, &[])], xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let requests = [(object::DESTROY, "destroy"), (object::ENTERED, "entered")];
        for (place, name) in requests {
            assert_eq!(TYPED.requests[usize::from(place)].name, name);
        }
    }
}
