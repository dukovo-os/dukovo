// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_frame_clock_v1`: when a window's frames must arrive, which
//! windowd tells each window that asks (ADR 1078,
//! `protocols/dukovo-frame-clock-v1.xml`).

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

use crate::{WL_OUTPUT, WL_SURFACE};

/// The smallest change of the lead the window server tells a program
/// of, in nanoseconds: a quarter of a millisecond.
pub const LEAD_STEP_NS: u32 = 250_000;

/// A message of `signature` that makes and ends nothing, which comes
/// with version `since`.
const fn message(
    name: &'static str,
    since: u32,
    signature: &'static [ArgumentType],
) -> MessageDesc {
    MessageDesc {
        name,
        signature,
        since,
        is_destructor: false,
        child_interface: None,
        arg_interfaces: &[],
    }
}

/// The request `destroy` of either interface.
const DESTROY: MessageDesc = MessageDesc {
    name: "destroy",
    signature: &[],
    since: 1,
    is_destructor: true,
    child_interface: None,
    arg_interfaces: &[],
};

/// `dukovo_frame_clock_manager_v1`: the global that gives windows their
/// frame clocks.
pub static MANAGER: Interface = Interface {
    name: "dukovo_frame_clock_manager_v1",
    version: 2,
    requests: &[
        DESTROY,
        MessageDesc {
            name: "get_frame_clock",
            signature: &[ArgumentType::NewId, ArgumentType::Object(AllowNull::No)],
            since: 1,
            is_destructor: false,
            child_interface: Some(&CLOCK),
            arg_interfaces: &[&WL_SURFACE],
        },
    ],
    events: &[],
    c_ptr: None,
};

/// `dukovo_frame_clock_v1`: when one window's frames must arrive.
pub static CLOCK: Interface = Interface {
    name: "dukovo_frame_clock_v1",
    version: 2,
    requests: &[DESTROY],
    events: &[
        MessageDesc {
            name: "output",
            signature: &[ArgumentType::Object(AllowNull::No)],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[&WL_OUTPUT],
        },
        message("timing", 1, &[ArgumentType::Uint; 3]),
        message("done", 1, &[]),
        message("about_to_show", 2, &[]),
        message("show_canceled", 2, &[]),
        message("screen_size", 2, &[ArgumentType::Uint; 2]),
    ],
    c_ptr: None,
};

/// The numbers of the manager's requests and errors.
pub mod manager {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `get_frame_clock`: the new object, then the surface.
    pub const GET_FRAME_CLOCK: u16 = 1;
    /// The error `already`.
    pub const ALREADY: u32 = 0;
    /// The error `role`.
    pub const ROLE: u32 = 1;
}

/// The numbers of a frame clock's request and events.
pub mod clock {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The event `output`: the output.
    pub const OUTPUT: u16 = 0;
    /// The event `timing`: refresh, lead, flags.
    pub const TIMING: u16 = 1;
    /// The event `done`.
    pub const DONE: u16 = 2;
    /// The event `about_to_show`, from version 2.
    pub const ABOUT_TO_SHOW: u16 = 3;
    /// The event `show_canceled`, from version 2.
    pub const SHOW_CANCELED: u16 = 4;
    /// The event `screen_size`, from version 2: width, height.
    pub const SCREEN_SIZE: u16 = 5;

    /// The version that has `about_to_show`, `show_canceled` and
    /// `screen_size`, and promises that every `wl_shm` pool is mapped
    /// read-only.
    pub const SINCE_HINTS: u32 = 2;
}

/// The bits of the `timing` event's flags.
pub mod flags {
    /// The screen refreshes when a frame is ready.
    pub const VARIABLE: u32 = 1;
}

/// What the `timing` event says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    /// The screen's refresh, in nanoseconds, or 0 while it is not
    /// known; the shortest one for a variable refresh.
    pub refresh_ns: u32,
    /// How long before a refresh a commit must arrive to show at it.
    pub lead_ns: u32,
    /// The [`flags`].
    pub flags: u32,
}

impl Timing {
    /// Whether a program told `self` is to be told `now`: the refresh
    /// or the flags changed, or the lead by [`LEAD_STEP_NS`] or more.
    pub fn differs(self, now: Timing) -> bool {
        (self.refresh_ns, self.flags) != (now.refresh_ns, now.flags)
            || self.lead_ns.abs_diff(now.lead_ns) >= LEAD_STEP_NS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::{self, Read};

    const XML: &str = include_str!("../protocols/dukovo-frame-clock-v1.xml");

    #[test]
    fn the_tables_are_the_xml() {
        let errors = [("error.already", manager::ALREADY), ("error.role", manager::ROLE)];
        let written: Vec<Read> = vec![
            xml::written(&MANAGER, &errors),
            xml::written(&CLOCK, &[("flags.variable", flags::VARIABLE)]),
        ];
        assert_eq!(written, xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        assert_eq!(MANAGER.requests[usize::from(manager::DESTROY)].name, "destroy");
        let get = &MANAGER.requests[usize::from(manager::GET_FRAME_CLOCK)];
        assert_eq!(get.name, "get_frame_clock");
        assert_eq!(CLOCK.requests[usize::from(clock::DESTROY)].name, "destroy");
        assert_eq!(CLOCK.events[usize::from(clock::OUTPUT)].name, "output");
        assert_eq!(CLOCK.events[usize::from(clock::TIMING)].name, "timing");
        assert_eq!(CLOCK.events[usize::from(clock::DONE)].name, "done");
        let hints = [
            (clock::ABOUT_TO_SHOW, "about_to_show"),
            (clock::SHOW_CANCELED, "show_canceled"),
            (clock::SCREEN_SIZE, "screen_size"),
        ];
        for (number, name) in hints {
            let event = &CLOCK.events[usize::from(number)];
            assert_eq!((event.name, event.since), (name, clock::SINCE_HINTS));
        }
    }

    #[test]
    fn both_interfaces_are_of_the_version_that_has_the_hints() {
        assert_eq!((MANAGER.version, CLOCK.version), (clock::SINCE_HINTS, clock::SINCE_HINTS));
    }

    #[test]
    fn the_xml_says_how_small_a_change_of_the_lead_is_told() {
        assert_eq!(LEAD_STEP_NS, 1_000_000 / 4);
        let words = XML.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains("changes by a quarter of a millisecond or more"));
    }

    #[test]
    fn a_program_is_told_of_a_new_refresh_or_flags_and_of_a_lead_that_moved_a_step() {
        let told = Timing { refresh_ns: 16_666_667, lead_ns: 3_000_000, flags: 0 };
        assert!(!told.differs(told));
        assert!(!told.differs(Timing { lead_ns: 3_249_999, ..told }));
        assert!(!told.differs(Timing { lead_ns: 2_750_001, ..told }));
        assert!(told.differs(Timing { lead_ns: 3_250_000, ..told }));
        assert!(told.differs(Timing { lead_ns: 2_750_000, ..told }));
        assert!(told.differs(Timing { refresh_ns: 8_333_333, ..told }));
        assert!(told.differs(Timing { flags: flags::VARIABLE, ..told }));
    }
}
