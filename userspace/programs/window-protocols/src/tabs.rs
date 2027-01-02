// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_tabs_v1`: windows of one program as tabs in one frame
//! (`protocols/dukovo-tabs-v1.xml`). A program says which of its windows
//! go together and asks for what its Window menu offers; the window server
//! draws the bar of tabs and does what the person asks of it.

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

use crate::XDG_TOPLEVEL;

/// `dukovo_tabs_manager_v1`: the global that gives windows their tabs
/// objects.
pub static MANAGER: Interface = Interface {
    name: "dukovo_tabs_manager_v1",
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
            name: "get_tabs",
            signature: &[ArgumentType::NewId, ArgumentType::Object(AllowNull::No)],
            since: 1,
            is_destructor: false,
            child_interface: Some(&TABS),
            arg_interfaces: &[&XDG_TOPLEVEL],
        },
    ],
    events: &[],
    c_ptr: None,
};

/// `dukovo_tabs_v1`: one window as a tab.
pub static TABS: Interface = Interface {
    name: "dukovo_tabs_v1",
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
            name: "set_group",
            signature: &[ArgumentType::Uint, ArgumentType::Uint, ArgumentType::Str(AllowNull::No)],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "open_beside",
            signature: &[ArgumentType::Object(AllowNull::No)],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[&XDG_TOPLEVEL],
        },
        MessageDesc {
            name: "show_next",
            signature: &[],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "show_previous",
            signature: &[],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "move_out",
            signature: &[],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "merge_all",
            signature: &[],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
    ],
    events: &[
        MessageDesc {
            name: "new_tab",
            signature: &[],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "tabs",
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
    /// The request `get_tabs`: the new object, then the toplevel.
    pub const GET_TABS: u16 = 1;
    /// The error `already_exists`.
    pub const ALREADY_EXISTS: u32 = 0;
}

/// The numbers of a tabs object's requests, events and errors.
pub mod object {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `set_group`: mode, flags, name.
    pub const SET_GROUP: u16 = 1;
    /// The request `open_beside`: the other window's toplevel.
    pub const OPEN_BESIDE: u16 = 2;
    /// The request `show_next`.
    pub const SHOW_NEXT: u16 = 3;
    /// The request `show_previous`.
    pub const SHOW_PREVIOUS: u16 = 4;
    /// The request `move_out`.
    pub const MOVE_OUT: u16 = 5;
    /// The request `merge_all`.
    pub const MERGE_ALL: u16 = 6;
    /// The event `new_tab`.
    pub const NEW_TAB: u16 = 0;
    /// The event `tabs`: place, count, others.
    pub const TABS: u16 = 1;
    /// The error `invalid_group`.
    pub const INVALID_GROUP: u32 = 0;
    /// The flag `always`.
    pub const ALWAYS: u32 = 1;
    /// The flag `makes_tabs`.
    pub const MAKES_TABS: u32 = 2;
}

/// How many bytes the name of a group has at the most: more than any type's
/// or file's name in it needs.
pub const NAME_MOST: usize = 128;

/// How many tabs a frame has at the most. A bar with more is one nobody finds
/// a tab in, and each is a window whose picture the window server keeps.
pub const TABS_MOST: usize = 100;

/// Whether a window opens as a tab, as `set_group` says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The window is alone in its frame.
    #[default]
    Never = 0,
    /// As the person's setting for new windows says.
    Automatic = 1,
    /// In the frame of the group's window the person used last.
    Preferred = 2,
}

impl Mode {
    /// The mode `value` names in a `set_group` request, if any.
    pub const fn of(value: u32) -> Option<Mode> {
        match value {
            0 => Some(Mode::Never),
            1 => Some(Mode::Automatic),
            2 => Some(Mode::Preferred),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-tabs-v1.xml");

    #[test]
    fn the_tables_are_the_xml() {
        let entries = [
            ("mode.never", Mode::Never as u32),
            ("mode.automatic", Mode::Automatic as u32),
            ("mode.preferred", Mode::Preferred as u32),
            ("flags.always", object::ALWAYS),
            ("flags.makes_tabs", object::MAKES_TABS),
            ("error.invalid_group", object::INVALID_GROUP),
        ];
        let written = vec![
            xml::written(&MANAGER, &[("error.already_exists", manager::ALREADY_EXISTS)]),
            xml::written(&TABS, &entries),
        ];
        assert_eq!(written, xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let manager = [(manager::DESTROY, "destroy"), (manager::GET_TABS, "get_tabs")];
        for (number, name) in manager {
            assert_eq!(MANAGER.requests[usize::from(number)].name, name);
        }
        let requests = [
            (object::DESTROY, "destroy"),
            (object::SET_GROUP, "set_group"),
            (object::OPEN_BESIDE, "open_beside"),
            (object::SHOW_NEXT, "show_next"),
            (object::SHOW_PREVIOUS, "show_previous"),
            (object::MOVE_OUT, "move_out"),
            (object::MERGE_ALL, "merge_all"),
        ];
        for (number, name) in requests {
            assert_eq!(TABS.requests[usize::from(number)].name, name);
        }
        assert_eq!(TABS.events[usize::from(object::NEW_TAB)].name, "new_tab");
        assert_eq!(TABS.events[usize::from(object::TABS)].name, "tabs");
    }

    #[test]
    fn a_mode_is_read_from_its_value() {
        for mode in [Mode::Never, Mode::Automatic, Mode::Preferred] {
            assert_eq!(Mode::of(mode as u32), Some(mode));
        }
        assert_eq!(Mode::of(3), None);
    }

    #[test]
    fn the_limits_are_those_the_xml_names() {
        assert!(XML.contains(&format!("at most {NAME_MOST} bytes long")));
        assert!(XML.contains(&format!("the frame has {TABS_MOST} tabs")));
    }
}
