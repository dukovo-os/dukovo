// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_drag_v1`: what a window needs to know of a drag from another
//! program (`protocols/dukovo-drag-v1.xml`, ADR 1227), and the kinds of data
//! that files and a program's own drags go by.

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

use crate::WL_SURFACE;

/// The kind of data of a drag that is for the windows of its own program: no
/// other program is told of it. A program that offers it draws the drag's
/// picture in its own windows itself.
pub const OWN_KIND: &str = "application/x-dukovo-drag";

/// The kind of data that files are dragged and copied as: a ticket of
/// docd(8), which hands the files to the program that brings it.
pub const FILES_KIND: &str = "application/x-dukovo-files";

/// What the window server asks for in place of [`FILES_KIND`] when the person
/// held Alt as they dropped: a ticket by which the files can be changed too.
pub const FILES_TO_CHANGE: &str = "application/x-dukovo-files;change";

/// `dukovo_drag_v1`: the global that programs bind.
pub static DRAG: Interface = Interface {
    name: "dukovo_drag_v1",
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
            name: "takes",
            signature: &[ArgumentType::Object(AllowNull::No), ArgumentType::Str(AllowNull::No)],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[&WL_SURFACE],
        },
    ],
    events: &[
        MessageDesc {
            name: "held",
            signature: &[ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "picture",
            signature: &[ArgumentType::Int; 4],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "asked",
            signature: &[],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
    ],
    c_ptr: None,
};

/// The numbers of the object's requests and events.
pub mod object {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `takes`: a window's surface, and the kinds.
    pub const TAKES: u16 = 1;

    /// The event `held`: the modifier keys.
    pub const HELD: u16 = 0;
    /// The event `picture`: where the picture's corner is from the pointer,
    /// and its size.
    pub const PICTURE: u16 = 1;
    /// The event `asked`.
    pub const ASKED: u16 = 2;
}

/// The modifier keys that the person holds while they drag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// Shift.
    pub shift: bool,
    /// Ctrl.
    pub ctrl: bool,
    /// Alt.
    pub alt: bool,
    /// The Super key.
    pub logo: bool,
}

impl Held {
    /// The keys as the event says them.
    #[must_use]
    pub fn bits(self) -> u32 {
        [self.shift, self.ctrl, self.alt, self.logo]
            .into_iter()
            .zip(0..)
            .map(|(held, place)| u32::from(held) << place)
            .sum()
    }

    /// The keys that the event says.
    #[must_use]
    pub fn of(bits: u32) -> Held {
        let held = |place: u32| bits >> place & 1 == 1;
        Held { shift: held(0), ctrl: held(1), alt: held(2), logo: held(3) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-drag-v1.xml");

    #[test]
    fn the_table_is_the_xml() {
        let one = |held: Held| held.bits();
        let entries = [
            ("modifier.shift", one(Held { shift: true, ..Held::default() })),
            ("modifier.ctrl", one(Held { ctrl: true, ..Held::default() })),
            ("modifier.alt", one(Held { alt: true, ..Held::default() })),
            ("modifier.super", one(Held { logo: true, ..Held::default() })),
        ];
        assert_eq!(vec![xml::written(&DRAG, &entries)], xml::read(XML));
        for kind in [OWN_KIND, FILES_KIND, FILES_TO_CHANGE] {
            assert!(XML.contains(kind), "{kind}");
        }
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        for (place, name) in [(object::DESTROY, "destroy"), (object::TAKES, "takes")] {
            assert_eq!(DRAG.requests[usize::from(place)].name, name);
        }
        let events =
            [(object::HELD, "held"), (object::PICTURE, "picture"), (object::ASKED, "asked")];
        for (place, name) in events {
            assert_eq!(DRAG.events[usize::from(place)].name, name);
        }
    }

    #[test]
    fn the_keys_held_are_read_as_they_were_said() {
        for bits in 0..16 {
            assert_eq!(Held::of(bits).bits(), bits);
        }
        assert_eq!(Held::of(0xffff_fff0), Held::default());
    }
}
