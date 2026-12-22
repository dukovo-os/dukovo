// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_power_v1`: what powers the machine, and its sleep, which windowd
//! tells every program (ADR 1183, `protocols/dukovo-power-v1.xml`,
//! dukovo-power(7)).

use wayland_backend::protocol::{ArgumentType, Interface, MessageDesc};

const fn event(name: &'static str, signature: &'static [ArgumentType]) -> MessageDesc {
    MessageDesc {
        name,
        signature,
        since: 1,
        is_destructor: false,
        child_interface: None,
        arg_interfaces: &[],
    }
}

/// `dukovo_power_v1`: the global every program may bind.
pub static POWER: Interface = Interface {
    name: "dukovo_power_v1",
    version: 1,
    requests: &[MessageDesc {
        name: "destroy",
        signature: &[],
        since: 1,
        is_destructor: true,
        child_interface: None,
        arg_interfaces: &[],
    }],
    events: &[
        event("state", &[ArgumentType::Uint, ArgumentType::Uint]),
        event("sleep", &[]),
        event("wake", &[ArgumentType::Uint]),
    ],
    c_ptr: None,
};

/// The numbers of the power object's request and events.
pub mod object {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The event `state`: the source, then the use.
    pub const STATE: u16 = 0;
    /// The event `sleep`.
    pub const SLEEP: u16 = 1;
    /// The event `wake`: seconds.
    pub const WAKE: u16 = 2;
}

/// What powers the machine and how much it is to use, as the `state` event
/// says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct State {
    /// The machine runs on its battery.
    pub on_battery: bool,
    /// It is to use as little power as possible.
    pub saving: bool,
}

impl State {
    /// The state of the event's two values. One this version does not name
    /// is taken for mains, and for normal use.
    pub const fn of(source: u32, r#use: u32) -> State {
        State { on_battery: source == 1, saving: r#use == 1 }
    }

    /// The event's two values: the source, then the use.
    pub const fn values(self) -> (u32, u32) {
        (self.on_battery as u32, self.saving as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-power-v1.xml");

    #[test]
    fn the_tables_are_the_xml() {
        let on = State { on_battery: true, saving: true }.values();
        let off = State::default().values();
        let entries = [
            ("source.mains", off.0),
            ("source.battery", on.0),
            ("use.normal", off.1),
            ("use.saving", on.1),
        ];
        assert_eq!(vec![xml::written(&POWER, &entries)], xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        assert_eq!(POWER.requests[usize::from(object::DESTROY)].name, "destroy");
        let events = [(object::STATE, "state"), (object::SLEEP, "sleep"), (object::WAKE, "wake")];
        assert_eq!(POWER.events.len(), events.len());
        for (number, name) in events {
            assert_eq!(POWER.events[usize::from(number)].name, name);
        }
    }

    #[test]
    fn a_state_reads_as_it_is_written() {
        for (on_battery, saving) in [(false, false), (true, false), (false, true), (true, true)] {
            let state = State { on_battery, saving };
            let (source, r#use) = state.values();
            assert_eq!(State::of(source, r#use), state);
        }
        assert_eq!(State::of(2, 2), State::default());
    }
}
