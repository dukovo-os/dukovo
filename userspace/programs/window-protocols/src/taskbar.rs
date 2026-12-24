// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_taskbar_v1`: what a program's button on the taskbar says
//! beside its icon (`protocols/dukovo-taskbar-v1.xml`). The progress it
//! names is [`Progress`](crate::shell::Progress), as the desktop is told
//! of it.

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

use crate::XDG_TOPLEVEL;

/// `dukovo_taskbar_v1`, the global and all there is of the protocol.
pub static TASKBAR: Interface = Interface {
    name: "dukovo_taskbar_v1",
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
            name: "set_progress",
            signature: &[
                ArgumentType::Object(AllowNull::No),
                ArgumentType::Uint,
                ArgumentType::Uint,
            ],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[&XDG_TOPLEVEL],
        },
        MessageDesc {
            name: "set_badge",
            signature: &[ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "request_attention",
            signature: &[ArgumentType::Object(AllowNull::No)],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[&XDG_TOPLEVEL],
        },
    ],
    events: &[],
    c_ptr: None,
};

/// The numbers of the requests and the error.
pub mod numbers {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `set_progress`: the toplevel, the kind, done of 1000.
    pub const SET_PROGRESS: u16 = 1;
    /// The request `set_badge`: the count.
    pub const SET_BADGE: u16 = 2;
    /// The request `request_attention`: the toplevel.
    pub const REQUEST_ATTENTION: u16 = 3;
    /// The error `invalid_progress`.
    pub const INVALID_PROGRESS: u32 = 0;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Progress;
    use crate::xml::{self, Read};

    const XML: &str = include_str!("../protocols/dukovo-taskbar-v1.xml");

    #[test]
    fn the_table_is_the_xml() {
        let entries = [
            ("progress.none", Progress::None as u32),
            ("progress.normal", Progress::Normal as u32),
            ("progress.paused", Progress::Paused as u32),
            ("progress.failed", Progress::Failed as u32),
            ("progress.busy", Progress::Busy as u32),
            ("error.invalid_progress", numbers::INVALID_PROGRESS),
        ];
        let written: Vec<Read> = vec![xml::written(&TASKBAR, &entries)];
        assert_eq!(written, xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let name = |opcode: u16| TASKBAR.requests[usize::from(opcode)].name;
        assert_eq!(name(numbers::DESTROY), "destroy");
        assert_eq!(name(numbers::SET_PROGRESS), "set_progress");
        assert_eq!(name(numbers::SET_BADGE), "set_badge");
        assert_eq!(name(numbers::REQUEST_ATTENTION), "request_attention");
    }
}
