// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_accessibility_v1`: a program says what its windows hold, for
//! the desktop's screen reader and its magnifier (ADR 0880,
//! `protocols/dukovo-accessibility-v1.xml`). What an update holds is
//! the `reading` library's to say (dukovo-accessibility(7)).

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

use crate::XDG_TOPLEVEL;

/// How many bytes an update has at the most.
pub const UPDATE_MOST: u32 = 256 * 1024;

/// `dukovo_accessibility_manager_v1`: the global that gives windows
/// their accessible objects.
pub static MANAGER: Interface = Interface {
    name: "dukovo_accessibility_manager_v1",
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
            name: "get_accessible",
            signature: &[ArgumentType::NewId, ArgumentType::Object(AllowNull::No)],
            since: 1,
            is_destructor: false,
            child_interface: Some(&ACCESSIBLE),
            arg_interfaces: &[&XDG_TOPLEVEL],
        },
    ],
    events: &[],
    c_ptr: None,
};

/// `dukovo_accessible_v1`: what one window holds, as its program says
/// it.
pub static ACCESSIBLE: Interface = Interface {
    name: "dukovo_accessible_v1",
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
            name: "spot",
            signature: &[
                ArgumentType::Uint,
                ArgumentType::Int,
                ArgumentType::Int,
                ArgumentType::Int,
                ArgumentType::Int,
            ],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "update",
            signature: &[ArgumentType::Fd, ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
    ],
    events: &[
        MessageDesc {
            name: "wanted",
            signature: &[ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "act",
            signature: &[ArgumentType::Uint; 3],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
    ],
    c_ptr: None,
};

/// The numbers of the manager's requests and errors.
pub mod manager {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `get_accessible`: the new object, then the toplevel.
    pub const GET_ACCESSIBLE: u16 = 1;
    /// The error `already`.
    pub const ALREADY: u32 = 0;
}

/// The numbers of an accessible object's requests, events and errors.
pub mod accessible {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `spot`: kind, x, y, width, height.
    pub const SPOT: u16 = 1;
    /// The request `update`: the file, then its size.
    pub const UPDATE: u16 = 2;
    /// The event `wanted`: what.
    pub const WANTED: u16 = 0;
    /// The event `act`: node, action, serial.
    pub const ACT: u16 = 1;
    /// The error `too_large`.
    pub const TOO_LARGE: u32 = 0;
}

/// The bits of the `wanted` event.
pub mod wanted {
    /// Updates of the window's tree, for a screen reader.
    pub const TREE: u32 = 1;
    /// Where the focus and the text cursor are.
    pub const SPOT: u32 = 2;
}

/// Which spot a `spot` request names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// What has the keyboard.
    Focus = 0,
    /// The text cursor.
    Caret = 1,
}

impl Spot {
    /// The spot `value` names in a `spot` request, if any.
    pub const fn of(value: u32) -> Option<Spot> {
        match value {
            0 => Some(Spot::Focus),
            1 => Some(Spot::Caret),
            _ => None,
        }
    }
}

/// What the screen reader asks of a node, as the `act` event says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Give the node the keyboard.
    Focus = 0,
    /// Do what a click on the node does.
    Press = 1,
    /// Scroll the node into sight.
    Show = 2,
}

impl Action {
    /// The action `value` names, if this version names one by it.
    pub const fn of(value: u32) -> Option<Action> {
        match value {
            0 => Some(Action::Focus),
            1 => Some(Action::Press),
            2 => Some(Action::Show),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::{self, Read};

    const XML: &str = include_str!("../protocols/dukovo-accessibility-v1.xml");

    #[test]
    fn the_tables_are_the_xml() {
        let entries = [
            ("error.too_large", accessible::TOO_LARGE),
            ("wanted.tree", wanted::TREE),
            ("wanted.spot", wanted::SPOT),
            ("spot_kind.focus", Spot::Focus as u32),
            ("spot_kind.caret", Spot::Caret as u32),
            ("action.focus", Action::Focus as u32),
            ("action.press", Action::Press as u32),
            ("action.show", Action::Show as u32),
        ];
        let written: Vec<Read> = vec![
            xml::written(&MANAGER, &[("error.already", manager::ALREADY)]),
            xml::written(&ACCESSIBLE, &entries),
        ];
        assert_eq!(written, xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        assert_eq!(MANAGER.requests[usize::from(manager::DESTROY)].name, "destroy");
        assert_eq!(MANAGER.requests[usize::from(manager::GET_ACCESSIBLE)].name, "get_accessible");
        assert_eq!(ACCESSIBLE.requests[usize::from(accessible::DESTROY)].name, "destroy");
        assert_eq!(ACCESSIBLE.requests[usize::from(accessible::SPOT)].name, "spot");
        assert_eq!(ACCESSIBLE.requests[usize::from(accessible::UPDATE)].name, "update");
        assert_eq!(ACCESSIBLE.events[usize::from(accessible::WANTED)].name, "wanted");
        assert_eq!(ACCESSIBLE.events[usize::from(accessible::ACT)].name, "act");
    }

    #[test]
    fn the_xml_says_how_large_an_update_may_be() {
        assert!(XML.contains(&format!("more than {UPDATE_MOST} bytes")));
    }

    #[test]
    fn spots_and_actions_are_read_from_their_values() {
        for spot in [Spot::Focus, Spot::Caret] {
            assert_eq!(Spot::of(spot as u32), Some(spot));
        }
        for action in [Action::Focus, Action::Press, Action::Show] {
            assert_eq!(Action::of(action as u32), Some(action));
        }
        assert_eq!((Spot::of(2), Action::of(3)), (None, None));
    }
}
