// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_accessibility_v1`: a program says what its windows hold, for
//! the desktop's screen reader and its magnifier (ADRs 0880 and 1020,
//! `protocols/dukovo-accessibility-v1.xml`). What an update holds is
//! the `reading` library's to say (dukovo-accessibility(7)).

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

use crate::{WL_SURFACE, XDG_TOPLEVEL};

/// How many bytes an update's file has at the most: a whole update of
/// version 1, or one piece of version 2's.
pub const UPDATE_MOST: u32 = 256 * 1024;

/// How many pieces an update has at the most, the last one too: its
/// `update_part` requests and the `update` that ends them.
pub const PIECES_MOST: u32 = 64;

/// The most bytes the argument of an `act_on` has: a command's ID, a
/// value or a selection is far shorter, and a message of the protocol
/// holds no more than 4096 bytes.
pub const ARGUMENT_MOST: usize = 1024;

/// `dukovo_accessibility_manager_v1`: the global that gives windows
/// their accessible objects.
pub static MANAGER: Interface = Interface {
    name: "dukovo_accessibility_manager_v1",
    version: 3,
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
        MessageDesc {
            name: "get_shell_accessible",
            signature: &[ArgumentType::NewId, ArgumentType::Object(AllowNull::No)],
            since: 3,
            is_destructor: false,
            child_interface: Some(&ACCESSIBLE),
            arg_interfaces: &[&WL_SURFACE],
        },
    ],
    events: &[],
    c_ptr: None,
};

/// `dukovo_accessible_v1`: what one window holds, as its program says
/// it.
pub static ACCESSIBLE: Interface = Interface {
    name: "dukovo_accessible_v1",
    version: 3,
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
        MessageDesc {
            name: "update_part",
            signature: &[ArgumentType::Fd, ArgumentType::Uint],
            since: 2,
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
        MessageDesc {
            name: "act_on",
            signature: &[
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Str(AllowNull::No),
                ArgumentType::Uint,
            ],
            since: 2,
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
    /// The request `get_shell_accessible`, of version 3: the new object,
    /// then the surface.
    pub const GET_SHELL_ACCESSIBLE: u16 = 2;
    /// The version that has `get_shell_accessible`.
    pub const SHELL_SINCE: u32 = 3;
    /// The error `already`.
    pub const ALREADY: u32 = 0;
    /// The error `role`.
    pub const ROLE: u32 = 1;
}

/// The numbers of an accessible object's requests, events and errors.
pub mod accessible {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `spot`: kind, x, y, width, height.
    pub const SPOT: u16 = 1;
    /// The request `update`: the file, then its size.
    pub const UPDATE: u16 = 2;
    /// The request `update_part`, of version 2: the file, then its
    /// size.
    pub const UPDATE_PART: u16 = 3;
    /// The event `wanted`: what.
    pub const WANTED: u16 = 0;
    /// The event `act`: node, action, serial.
    pub const ACT: u16 = 1;
    /// The event `act_on`, of version 2: node, action, argument,
    /// serial.
    pub const ACT_ON: u16 = 2;
    /// The version that has `update_part` and `act_on`.
    pub const PARTS_SINCE: u32 = 2;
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

/// What the screen reader asks of a node, as the `act` event says it,
/// or from [`Action::SetValue`] on the `act_on` event of version 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Give the node the keyboard.
    Focus = 0,
    /// Do what a click on the node does.
    Press = 1,
    /// Scroll the node into sight.
    Show = 2,
    /// Give the node the value the argument holds.
    SetValue = 3,
    /// Raise the node's value a step.
    Increment = 4,
    /// Lower the node's value a step.
    Decrement = 5,
    /// Show the node's children.
    Expand = 6,
    /// Fold the node's children away.
    Collapse = 7,
    /// Select the node's text the argument names: anchor row and
    /// character, then end row and character.
    SetSelection = 8,
    /// Open the node's context menu.
    ShowMenu = 9,
    /// Run the node's command whose ID the argument is.
    Run = 10,
}

impl Action {
    /// Every action, in the order of their values.
    pub const ALL: [Action; 11] = [
        Action::Focus,
        Action::Press,
        Action::Show,
        Action::SetValue,
        Action::Increment,
        Action::Decrement,
        Action::Expand,
        Action::Collapse,
        Action::SetSelection,
        Action::ShowMenu,
        Action::Run,
    ];

    /// The action `value` names, if this version names one by it.
    pub fn of(value: u32) -> Option<Action> {
        Action::ALL.get(usize::try_from(value).ok()?).copied()
    }

    /// Whether the action is one of the `act_on` event's, which came
    /// with version 2, rather than the `act` event's.
    pub const fn has_argument(self) -> bool {
        self as u32 >= Action::SetValue as u32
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
            ("action.set_value", Action::SetValue as u32),
            ("action.increment", Action::Increment as u32),
            ("action.decrement", Action::Decrement as u32),
            ("action.expand", Action::Expand as u32),
            ("action.collapse", Action::Collapse as u32),
            ("action.set_selection", Action::SetSelection as u32),
            ("action.show_menu", Action::ShowMenu as u32),
            ("action.run", Action::Run as u32),
        ];
        let written: Vec<Read> = vec![
            xml::written(
                &MANAGER,
                &[("error.already", manager::ALREADY), ("error.role", manager::ROLE)],
            ),
            xml::written(&ACCESSIBLE, &entries),
        ];
        assert_eq!(written, xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        assert_eq!(MANAGER.requests[usize::from(manager::DESTROY)].name, "destroy");
        assert_eq!(MANAGER.requests[usize::from(manager::GET_ACCESSIBLE)].name, "get_accessible");
        let shell = &MANAGER.requests[usize::from(manager::GET_SHELL_ACCESSIBLE)];
        assert_eq!((shell.name, shell.since), ("get_shell_accessible", manager::SHELL_SINCE));
        assert_eq!(ACCESSIBLE.requests[usize::from(accessible::DESTROY)].name, "destroy");
        assert_eq!(ACCESSIBLE.requests[usize::from(accessible::SPOT)].name, "spot");
        assert_eq!(ACCESSIBLE.requests[usize::from(accessible::UPDATE)].name, "update");
        let part = &ACCESSIBLE.requests[usize::from(accessible::UPDATE_PART)];
        assert_eq!((part.name, part.since), ("update_part", accessible::PARTS_SINCE));
        assert_eq!(ACCESSIBLE.events[usize::from(accessible::WANTED)].name, "wanted");
        assert_eq!(ACCESSIBLE.events[usize::from(accessible::ACT)].name, "act");
        let act_on = &ACCESSIBLE.events[usize::from(accessible::ACT_ON)];
        assert_eq!((act_on.name, act_on.since), ("act_on", accessible::PARTS_SINCE));
    }

    #[test]
    fn the_xml_says_how_large_an_update_may_be() {
        assert!(XML.contains(&format!("more than {UPDATE_MOST} bytes")));
        assert!(XML.contains(&format!("more than {PIECES_MOST} pieces")));
        let whole = u64::from(UPDATE_MOST) * u64::from(PIECES_MOST);
        assert!(XML.contains(&format!("{} MiB at the most", whole >> 20)));
    }

    #[test]
    fn spots_and_actions_are_read_from_their_values() {
        for spot in [Spot::Focus, Spot::Caret] {
            assert_eq!(Spot::of(spot as u32), Some(spot));
        }
        for (value, action) in (0..).zip(Action::ALL) {
            assert_eq!((action as u32, Action::of(value)), (value, Some(action)));
            assert_eq!(action.has_argument(), value >= 3);
        }
        assert_eq!((Spot::of(2), Action::of(11)), (None, None));
    }
}
