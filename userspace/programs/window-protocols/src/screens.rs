// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_screens_v1`: a number that windowd shows on a screen for a
//! moment, so that the person can tell the screens apart
//! (`protocols/dukovo-screens-v1.xml`).

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

/// The most bytes of a screen's name.
pub const NAME_MOST: usize = 128;

/// The largest number a screen shows; the smallest is 1.
pub const NUMBER_MOST: u32 = 99;

/// `dukovo_screens_v1`: the global every program may bind but one in a
/// sandbox.
pub static SCREENS: Interface = Interface {
    name: "dukovo_screens_v1",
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
            name: "show_number",
            signature: &[ArgumentType::Str(AllowNull::No), ArgumentType::Uint],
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
    /// The request `show_number`: the screen's name, then the number.
    pub const SHOW_NUMBER: u16 = 1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-screens-v1.xml");

    #[test]
    fn the_tables_are_the_xml() {
        assert_eq!(vec![xml::written(&SCREENS, &[])], xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let requests = [(object::DESTROY, "destroy"), (object::SHOW_NUMBER, "show_number")];
        assert_eq!(SCREENS.requests.len(), requests.len());
        for (number, name) in requests {
            assert_eq!(SCREENS.requests[usize::from(number)].name, name);
        }
    }
}
