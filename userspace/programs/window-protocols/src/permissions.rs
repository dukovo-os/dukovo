// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_permissions_v1`: the permissions an app asks for while it runs,
//! which the window server puts to the person (ADR 1270,
//! `protocols/dukovo-permissions-v1.xml`).

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

/// How many bytes the name of a permission has at the most.
pub const PERMISSION_MOST: usize = 64;

/// How many bytes an app's reason has at the most: what fits on a card in
/// a few lines.
pub const REASON_MOST: usize = 400;

const fn message(
    name: &'static str,
    signature: &'static [ArgumentType],
    is_destructor: bool,
) -> MessageDesc {
    MessageDesc {
        name,
        signature,
        since: 1,
        is_destructor,
        child_interface: None,
        arg_interfaces: &[],
    }
}

/// `dukovo_permissions_v1`: the global a program binds to ask for its
/// permissions.
pub static PERMISSIONS: Interface = Interface {
    name: "dukovo_permissions_v1",
    version: 1,
    requests: &[
        message("destroy", &[], true),
        message(
            "ask",
            &[
                ArgumentType::Str(AllowNull::No),
                ArgumentType::Str(AllowNull::No),
                ArgumentType::Uint,
            ],
            false,
        ),
    ],
    events: &[
        message("state", &[ArgumentType::Str(AllowNull::No), ArgumentType::Uint], false),
        message("answered", &[ArgumentType::Str(AllowNull::No), ArgumentType::Uint], false),
    ],
    c_ptr: None,
};

/// Where a permission stands: the numbers of the event `state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum State {
    /// The app's manifest does not name it.
    Undeclared = 0,
    /// The person was not asked.
    NotAsked = 1,
    /// The app may.
    Granted = 2,
    /// This run of the app may, until the session locks.
    GrantedOnce = 3,
    /// The person did not allow it.
    Denied = 4,
}

impl State {
    /// The state the number `number` stands for. One of a later version
    /// gives the app nothing.
    pub fn of(number: u32) -> State {
        match number {
            0 => State::Undeclared,
            1 => State::NotAsked,
            2 => State::Granted,
            3 => State::GrantedOnce,
            _ => State::Denied,
        }
    }
}

/// What became of a request to ask: the numbers of the event `answered`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Outcome {
    /// The person decided, as the last state says.
    Decided = 0,
    /// The person was not asked, or did not answer.
    NotNow = 1,
    /// The app's manifest does not name the permission.
    Undeclared = 2,
    /// The program is not a bundle's, or not its first process.
    NoApp = 3,
}

impl Outcome {
    /// The outcome the number `number` stands for. One of a later version
    /// says no more than that nothing was decided.
    pub fn of(number: u32) -> Outcome {
        match number {
            0 => Outcome::Decided,
            2 => Outcome::Undeclared,
            3 => Outcome::NoApp,
            _ => Outcome::NotNow,
        }
    }
}

/// The numbers of the object's requests, events and errors.
pub mod object {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `ask`: the permission, the reason, the event's serial.
    pub const ASK: u16 = 1;
    /// The event `state`: the permission, where it stands.
    pub const STATE: u16 = 0;
    /// The event `answered`: the permission, what became of the request.
    pub const ANSWERED: u16 = 1;
    /// The error `bad_text`.
    pub const BAD_TEXT: u32 = 0;
    /// The error `too_many`.
    pub const TOO_MANY: u32 = 1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-permissions-v1.xml");

    const STATES: [State; 5] =
        [State::Undeclared, State::NotAsked, State::Granted, State::GrantedOnce, State::Denied];
    const OUTCOMES: [Outcome; 4] =
        [Outcome::Decided, Outcome::NotNow, Outcome::Undeclared, Outcome::NoApp];

    #[test]
    fn the_table_is_the_xml() {
        let entries = [
            ("error.bad_text", object::BAD_TEXT),
            ("error.too_many", object::TOO_MANY),
            ("state.undeclared", State::Undeclared as u32),
            ("state.not_asked", State::NotAsked as u32),
            ("state.granted", State::Granted as u32),
            ("state.granted_once", State::GrantedOnce as u32),
            ("state.denied", State::Denied as u32),
            ("outcome.decided", Outcome::Decided as u32),
            ("outcome.not_now", Outcome::NotNow as u32),
            ("outcome.undeclared", Outcome::Undeclared as u32),
            ("outcome.no_app", Outcome::NoApp as u32),
        ];
        assert_eq!(vec![xml::written(&PERMISSIONS, &entries)], xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let name = |place: u16, of: &[MessageDesc]| of[usize::from(place)].name;
        assert_eq!(name(object::DESTROY, PERMISSIONS.requests), "destroy");
        assert_eq!(name(object::ASK, PERMISSIONS.requests), "ask");
        assert_eq!(name(object::STATE, PERMISSIONS.events), "state");
        assert_eq!(name(object::ANSWERED, PERMISSIONS.events), "answered");
    }

    #[test]
    fn a_number_reads_as_what_it_was_and_a_later_one_gives_nothing() {
        for state in STATES {
            assert_eq!(State::of(state as u32), state);
        }
        for outcome in OUTCOMES {
            assert_eq!(Outcome::of(outcome as u32), outcome);
        }
        assert_eq!((State::of(99), Outcome::of(99)), (State::Denied, Outcome::NotNow));
    }

    #[test]
    fn the_xml_says_how_long_each_text_may_be() {
        assert!(XML.contains(&format!("permission has at most {PERMISSION_MOST} bytes")));
        assert!(XML.contains(&format!("reason at most {REASON_MOST} bytes")));
    }
}
