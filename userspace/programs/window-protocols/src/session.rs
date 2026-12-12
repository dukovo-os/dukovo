// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_session_v1`: the names windows are known again by, for the
//! window server to show them where they were (ADR 0729), and, from
//! version 2, the person's session as a program hears of it: its
//! state, signing out, a newer version of the app, and confirming that
//! the person is at the screens (`protocols/dukovo-session-v1.xml`).

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

use crate::{WL_SURFACE, XDG_TOPLEVEL};

/// How many bytes a window's name has at the most.
pub const NAME_MOST: usize = 255;

/// How many bytes a reason for confirming the person has at the most.
pub const REASON_MOST: usize = 200;

/// The most a yes to `verify_person` may be kept, in milliseconds.
pub const WITHIN_MOST_MS: u32 = 300_000;

/// `dukovo_session_manager_v1`: the global that names windows and
/// makes session objects.
pub static MANAGER: Interface = Interface {
    name: "dukovo_session_manager_v1",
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
            name: "name_window",
            signature: &[ArgumentType::Object(AllowNull::No), ArgumentType::Str(AllowNull::No)],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[&XDG_TOPLEVEL],
        },
        MessageDesc {
            name: "get_session",
            signature: &[ArgumentType::NewId],
            since: 2,
            is_destructor: false,
            child_interface: Some(&SESSION),
            arg_interfaces: &[],
        },
    ],
    events: &[],
    c_ptr: None,
};

/// `dukovo_session_v1`: the person's session, as one program hears of
/// it.
pub static SESSION: Interface = Interface {
    name: "dukovo_session_v1",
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
            name: "unsaved",
            signature: &[ArgumentType::Uint, ArgumentType::Object(AllowNull::No)],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[&WL_SURFACE],
        },
        MessageDesc {
            name: "done",
            signature: &[ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "verify_person",
            signature: &[
                ArgumentType::Uint,
                ArgumentType::Object(AllowNull::No),
                ArgumentType::Str(AllowNull::No),
                ArgumentType::Uint,
            ],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[&WL_SURFACE],
        },
    ],
    events: &[
        MessageDesc {
            name: "state",
            signature: &[ArgumentType::Uint, ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "signing_out",
            signature: &[ArgumentType::Uint, ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "sign_out_canceled",
            signature: &[ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "updated",
            signature: &[ArgumentType::Str(AllowNull::No)],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "verified",
            signature: &[ArgumentType::Uint, ArgumentType::Uint, ArgumentType::Str(AllowNull::No)],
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
    /// The request `name_window`: the toplevel, then the name.
    pub const NAME_WINDOW: u16 = 1;
    /// The request `get_session` (since version 2): the new object.
    pub const GET_SESSION: u16 = 2;
    /// The error `bad_name`.
    pub const BAD_NAME: u32 = 0;
}

/// The numbers of the session object's requests, events, errors and
/// results.
pub mod object {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `unsaved`: the serial, then the surface.
    pub const UNSAVED: u16 = 1;
    /// The request `done`: the serial.
    pub const DONE: u16 = 2;
    /// The request `verify_person`: the program's number for it, the
    /// surface, the reason, and how long a yes may be kept.
    pub const VERIFY_PERSON: u16 = 3;
    /// The event `state`: locked, then front.
    pub const STATE: u16 = 0;
    /// The event `signing_out`: the serial, then whether forced.
    pub const SIGNING_OUT: u16 = 1;
    /// The event `sign_out_canceled`: the serial.
    pub const SIGN_OUT_CANCELED: u16 = 2;
    /// The event `updated`: the new version.
    pub const UPDATED: u16 = 3;
    /// The event `verified`: the program's number, the result, and
    /// the reason.
    pub const VERIFIED: u16 = 4;
    /// The error `bad_reason`.
    pub const BAD_REASON: u32 = 0;
    /// The result `yes`.
    pub const YES: u32 = 0;
    /// The result `canceled`.
    pub const CANCELED: u32 = 1;
    /// The result `unavailable`.
    pub const UNAVAILABLE: u32 = 2;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-session-v1.xml");

    #[test]
    fn the_table_is_the_xml() {
        let manager = xml::written(&MANAGER, &[("error.bad_name", manager::BAD_NAME)]);
        let entries = [
            ("error.bad_reason", object::BAD_REASON),
            ("result.yes", object::YES),
            ("result.canceled", object::CANCELED),
            ("result.unavailable", object::UNAVAILABLE),
        ];
        let written = vec![manager, xml::written(&SESSION, &entries)];
        assert_eq!(written, xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        assert_eq!(MANAGER.requests[usize::from(manager::DESTROY)].name, "destroy");
        assert_eq!(MANAGER.requests[usize::from(manager::NAME_WINDOW)].name, "name_window");
        assert_eq!(MANAGER.requests[usize::from(manager::GET_SESSION)].name, "get_session");
        let requests = [
            (object::DESTROY, "destroy"),
            (object::UNSAVED, "unsaved"),
            (object::DONE, "done"),
            (object::VERIFY_PERSON, "verify_person"),
        ];
        for (place, name) in requests {
            assert_eq!(SESSION.requests[usize::from(place)].name, name);
        }
        let events = [
            (object::STATE, "state"),
            (object::SIGNING_OUT, "signing_out"),
            (object::SIGN_OUT_CANCELED, "sign_out_canceled"),
            (object::UPDATED, "updated"),
            (object::VERIFIED, "verified"),
        ];
        for (place, name) in events {
            assert_eq!(SESSION.events[usize::from(place)].name, name);
        }
    }

    #[test]
    fn version_two_is_the_session_object_and_version_one_is_as_it_was() {
        assert_eq!(MANAGER.version, 2);
        for request in &MANAGER.requests[..2] {
            assert_eq!(request.since, 1);
        }
        assert_eq!(MANAGER.requests[usize::from(manager::GET_SESSION)].since, 2);
    }

    #[test]
    fn the_xml_says_how_long_a_reason_may_be() {
        assert!(XML.contains(&format!("longer than {REASON_MOST} bytes")));
        assert!(XML.contains(&format!("at most {WITHIN_MOST_MS}")));
    }

    #[test]
    fn the_xml_says_how_long_a_name_may_be() {
        assert!(XML.contains(&format!("longer than {NAME_MOST} bytes")));
        assert!(XML.contains(&format!("of more than {NAME_MOST}, or that is not UTF-8")));
    }
}
