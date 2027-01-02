// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_consent_v1`: the cards that ask the person before an AI
//! client uses their apps, and the marks that show one acting, between
//! actionsd(8) and the window server (ADR 1048,
//! `protocols/dukovo-consent-v1.xml`). What a card's file holds is the
//! `consent` library's to say. `dukovo_app_actions_v1`, of the same file,
//! is an app's side: with it an app asks for actionsd to come to it.

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

/// How many clients may be named as acting at once.
pub const CLIENTS_MOST: usize = 64;

/// How many cards may wait at once.
pub const CARDS_MOST: usize = 64;

/// How many bytes a client's name, or what it is doing, has at the most.
pub const TEXT_MOST: usize = 200;

/// How many bytes a card's file has at the most.
pub const FILE_MOST: usize = 256 * 1024;

/// How many bytes the file of a picture that a client gets has at the most:
/// what an answer to a client has room for, and a picture of a whole screen
/// needs less.
pub const PICTURE_MOST: usize = 8 * 1024 * 1024;

/// `dukovo_consent_v1`: the global actionsd binds, which the window
/// server offers on its connection to actionsd alone.
pub static CONSENT: Interface = Interface {
    name: "dukovo_consent_v1",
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
            name: "card",
            signature: &[
                ArgumentType::NewId,
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Fd,
                ArgumentType::Uint,
            ],
            since: 1,
            is_destructor: false,
            child_interface: Some(&CARD),
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "client",
            signature: &[
                ArgumentType::Uint,
                ArgumentType::Str(AllowNull::No),
                ArgumentType::Str(AllowNull::No),
            ],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "client_gone",
            signature: &[ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "acts",
            signature: &[
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Uint,
            ],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "done",
            signature: &[
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Uint,
            ],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "start",
            signature: &[ArgumentType::Uint, ArgumentType::Str(AllowNull::No), ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "typed",
            signature: &[
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Uint,
            ],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "ask_rule",
            signature: &[ArgumentType::Uint, ArgumentType::Str(AllowNull::No)],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "who_asked",
            signature: &[
                ArgumentType::Uint,
                ArgumentType::Str(AllowNull::No),
                ArgumentType::Str(AllowNull::No),
                ArgumentType::Uint,
            ],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "loosened",
            signature: &[
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Fd,
                ArgumentType::Uint,
            ],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "is_stopped",
            signature: &[ArgumentType::Uint, ArgumentType::Uint],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "client_key",
            signature: &[ArgumentType::Uint, ArgumentType::Str(AllowNull::No)],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "person_did",
            signature: &[
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Uint,
            ],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
    ],
    events: &[
        event("session", &[ArgumentType::Uint, ArgumentType::Uint]),
        event("terminal", &[ArgumentType::Uint, ArgumentType::Uint]),
        event("locked", &[ArgumentType::Uint]),
        event(
            "started",
            &[
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Uint,
                ArgumentType::Str(AllowNull::No),
            ],
        ),
        event("was_typed", &[ArgumentType::Uint, ArgumentType::Uint]),
        event("rule", &[ArgumentType::Uint, ArgumentType::Uint]),
        event("who_asks", &[ArgumentType::Uint, ArgumentType::Str(AllowNull::No)]),
        event("app_wants", &[ArgumentType::Uint, ArgumentType::Uint]),
        event("may_act_loosened", &[ArgumentType::Uint, ArgumentType::Uint]),
        event("stopped", &[ArgumentType::Uint, ArgumentType::Uint]),
        event("app_connection", &[ArgumentType::Str(AllowNull::No), ArgumentType::Fd]),
        event("picture", &[ArgumentType::Uint, ArgumentType::Fd, ArgumentType::Uint]),
        event("did", &[ArgumentType::Uint, ArgumentType::Uint]),
    ],
    c_ptr: None,
};

/// `dukovo_app_actions_v1`: the global with which an app asks for the
/// service, offered to every program of the desktop's.
pub static APP_ACTIONS: Interface = Interface {
    name: "dukovo_app_actions_v1",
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
            name: "wants_service",
            signature: &[],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
    ],
    events: &[],
    c_ptr: None,
};

/// `dukovo_consent_card_v1`: one card that asks the person.
pub static CARD: Interface = Interface {
    name: "dukovo_consent_card_v1",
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
            name: "withdraw",
            signature: &[],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
    ],
    events: &[
        event("shown", &[]),
        event("answered", &[ArgumentType::Uint, ArgumentType::Uint]),
        event("may_act", &[ArgumentType::Uint]),
    ],
    c_ptr: None,
};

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

/// What the account's managers allow AI clients.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Rule {
    /// The person decides.
    Allowed = 0,
    /// A manager is asked first.
    Ask = 1,
    /// No AI client is allowed.
    Never = 2,
    /// Nobody could say: ask again before going on.
    Unknown = 3,
}

impl Rule {
    /// The rule the number `number` stands for. A number of a later
    /// version is never.
    pub fn of(number: u32) -> Rule {
        match number {
            0 => Rule::Allowed,
            1 => Rule::Ask,
            3 => Rule::Unknown,
            _ => Rule::Never,
        }
    }
}

/// How an app is started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum How {
    /// Its first window shows behind the active one.
    Shown = 0,
    /// It opens no window.
    Quiet = 1,
}

impl How {
    /// The way the number `number` stands for, or nothing for a number
    /// this version has no way for.
    pub fn of(number: u32) -> Option<How> {
        match number {
            0 => Some(How::Shown),
            1 => Some(How::Quiet),
            _ => None,
        }
    }
}

/// What the person answered a card, or why nobody did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Answer {
    /// No, this time.
    Refused = 0,
    /// Yes, this time.
    Allowed = 1,
    /// Yes, and do not ask again for this from this client.
    Relaxed = 2,
    /// Yes, and always for what the card names.
    Always = 3,
    /// No, and stop asking.
    Never = 4,
    /// No for now, and ask a manager.
    AskManager = 5,
    /// The person closed a card that offered no yes.
    Closed = 6,
    /// Nobody answered within a minute of its showing.
    Unanswered = 7,
    /// It did not come to be shown within five minutes.
    Waited = 8,
    /// The session was locked or another was in front for five minutes.
    Away = 9,
    /// The system does not allow what the card asks for.
    NotAllowed = 10,
}

impl Answer {
    /// The answer the number `number` stands for. A number of a later
    /// version is a refusal.
    pub fn of(number: u32) -> Answer {
        match number {
            1 => Answer::Allowed,
            2 => Answer::Relaxed,
            3 => Answer::Always,
            4 => Answer::Never,
            5 => Answer::AskManager,
            6 => Answer::Closed,
            7 => Answer::Unanswered,
            8 => Answer::Waited,
            9 => Answer::Away,
            10 => Answer::NotAllowed,
            _ => Answer::Refused,
        }
    }
}

/// The numbers of the object's requests, events and errors.
pub mod object {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `card`: the card, the client, whether it follows the last, the file, its size.
    pub const CARD: u16 = 1;
    /// The request `client`: the client, its name, what it is doing.
    pub const CLIENT: u16 = 2;
    /// The request `client_gone`: the client.
    pub const CLIENT_GONE: u16 = 3;
    /// The request `acts`: the client, the process (high, low), the surface.
    pub const ACTS: u16 = 4;
    /// The request `done`: as `acts`.
    pub const DONE: u16 = 5;
    /// The request `start`: the serial, the app, how.
    pub const START: u16 = 6;
    /// The request `typed`: the serial, the process and the terminal (high, low each).
    pub const TYPED: u16 = 7;
    /// The request `ask_rule`: the serial, and the name of a client or
    /// nothing.
    pub const ASK_RULE: u16 = 8;
    /// The request `who_asked`: the serial, the client's name, the command, how long ago.
    pub const WHO_ASKED: u16 = 9;
    /// The request `loosened`: the request's number, the client, the file, its size.
    pub const LOOSENED: u16 = 10;
    /// The request `is_stopped`: the last event `stopped` heard, whether they are.
    pub const IS_STOPPED: u16 = 11;
    /// The request `client_key`: the client, what its changes are noted by.
    pub const CLIENT_KEY: u16 = 12;
    /// The request `person_did`: the serial, the process (high, low), the press.
    pub const PERSON_DID: u16 = 13;
    /// The event `session`: the login session (high, low).
    pub const SESSION: u16 = 0;
    /// The event `terminal`: the process (high, low).
    pub const TERMINAL: u16 = 1;
    /// The event `locked`: whether it is locked.
    pub const LOCKED: u16 = 2;
    /// The event `started`: the serial, the process (high, low), why not.
    pub const STARTED: u16 = 3;
    /// The event `was_typed`: the serial, whether it was.
    pub const WAS_TYPED: u16 = 4;
    /// The event `rule`: the serial, the rule.
    pub const RULE: u16 = 5;
    /// The event `who_asks`: the serial, the app.
    pub const WHO_ASKS: u16 = 6;
    /// The event `app_wants`: the process (high, low).
    pub const APP_WANTS: u16 = 7;
    /// The event `may_act_loosened`: the request's number, the serial or 0.
    pub const MAY_ACT_LOOSENED: u16 = 8;
    /// The event `stopped`: its number, whether they are.
    pub const STOPPED: u16 = 9;
    /// The event `app_connection`: the app, the connection.
    pub const APP_CONNECTION: u16 = 10;
    /// The event `picture`: the serial, the file, its size.
    pub const PICTURE: u16 = 11;
    /// The event `did`: the serial, whether they did.
    pub const DID: u16 = 12;
    /// The error `bad_text`.
    pub const BAD_TEXT: u32 = 0;
    /// The error `bad_card`.
    pub const BAD_CARD: u32 = 1;
    /// The error `too_many`.
    pub const TOO_MANY: u32 = 2;
}

/// The numbers of the requests of an app's object.
pub mod app_actions {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `wants_service`.
    pub const WANTS_SERVICE: u16 = 1;
}

/// The numbers of a card's requests and events.
pub mod card {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `withdraw`.
    pub const WITHDRAW: u16 = 1;
    /// The event `shown`.
    pub const SHOWN: u16 = 0;
    /// The event `answered`: the answer, the choice.
    pub const ANSWERED: u16 = 1;
    /// The event `may_act`: the serial.
    pub const MAY_ACT: u16 = 2;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-consent-v1.xml");

    const ANSWERS: [(&str, Answer); 11] = [
        ("answer.refused", Answer::Refused),
        ("answer.allowed", Answer::Allowed),
        ("answer.relaxed", Answer::Relaxed),
        ("answer.always", Answer::Always),
        ("answer.never", Answer::Never),
        ("answer.ask_manager", Answer::AskManager),
        ("answer.closed", Answer::Closed),
        ("answer.unanswered", Answer::Unanswered),
        ("answer.waited", Answer::Waited),
        ("answer.away", Answer::Away),
        ("answer.not_allowed", Answer::NotAllowed),
    ];

    #[test]
    fn the_tables_are_the_xml() {
        let entries = [
            ("error.bad_text", object::BAD_TEXT),
            ("error.bad_card", object::BAD_CARD),
            ("error.too_many", object::TOO_MANY),
            ("rule.allowed", Rule::Allowed as u32),
            ("rule.ask", Rule::Ask as u32),
            ("rule.never", Rule::Never as u32),
            ("rule.unknown", Rule::Unknown as u32),
            ("how.shown", How::Shown as u32),
            ("how.quiet", How::Quiet as u32),
        ];
        let answers = ANSWERS.map(|(name, answer)| (name, answer as u32));
        let written = vec![
            xml::written(&CONSENT, &entries),
            xml::written(&APP_ACTIONS, &[]),
            xml::written(&CARD, &answers),
        ];
        assert_eq!(written, xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let requests = [
            (object::DESTROY, "destroy"),
            (object::CARD, "card"),
            (object::CLIENT, "client"),
            (object::CLIENT_GONE, "client_gone"),
            (object::ACTS, "acts"),
            (object::DONE, "done"),
            (object::START, "start"),
            (object::TYPED, "typed"),
            (object::ASK_RULE, "ask_rule"),
            (object::WHO_ASKED, "who_asked"),
            (object::LOOSENED, "loosened"),
            (object::IS_STOPPED, "is_stopped"),
            (object::CLIENT_KEY, "client_key"),
            (object::PERSON_DID, "person_did"),
        ];
        assert_eq!(requests.len(), CONSENT.requests.len());
        for (place, name) in requests {
            assert_eq!(CONSENT.requests[usize::from(place)].name, name);
        }
        let events = [
            (object::SESSION, "session"),
            (object::TERMINAL, "terminal"),
            (object::LOCKED, "locked"),
            (object::STARTED, "started"),
            (object::WAS_TYPED, "was_typed"),
            (object::RULE, "rule"),
            (object::WHO_ASKS, "who_asks"),
            (object::APP_WANTS, "app_wants"),
            (object::MAY_ACT_LOOSENED, "may_act_loosened"),
            (object::STOPPED, "stopped"),
            (object::APP_CONNECTION, "app_connection"),
            (object::PICTURE, "picture"),
            (object::DID, "did"),
        ];
        assert_eq!(events.len(), CONSENT.events.len());
        for (place, name) in events {
            assert_eq!(CONSENT.events[usize::from(place)].name, name);
        }
        for (place, name) in
            [(app_actions::DESTROY, "destroy"), (app_actions::WANTS_SERVICE, "wants_service")]
        {
            assert_eq!(APP_ACTIONS.requests[usize::from(place)].name, name);
        }
        for (place, name) in [(card::DESTROY, "destroy"), (card::WITHDRAW, "withdraw")] {
            assert_eq!(CARD.requests[usize::from(place)].name, name);
        }
        for (place, name) in
            [(card::SHOWN, "shown"), (card::ANSWERED, "answered"), (card::MAY_ACT, "may_act")]
        {
            assert_eq!(CARD.events[usize::from(place)].name, name);
        }
    }

    #[test]
    fn a_value_is_read_from_its_number_and_a_later_one_as_the_xml_says() {
        for (_, answer) in ANSWERS {
            assert_eq!(Answer::of(answer as u32), answer);
        }
        assert_eq!(Answer::of(99), Answer::Refused);
        for rule in [Rule::Allowed, Rule::Ask, Rule::Never, Rule::Unknown] {
            assert_eq!(Rule::of(rule as u32), rule);
        }
        assert_eq!(Rule::of(99), Rule::Never);
        for how in [How::Shown, How::Quiet] {
            assert_eq!(How::of(how as u32), Some(how));
        }
        assert_eq!(How::of(2), None);
    }

    #[test]
    fn the_xml_says_how_much_there_may_be() {
        let said = XML.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(said.matches(&format!("size bytes, at most {FILE_MOST},")).count(), 2);
        assert_eq!(said.matches(&format!("size bytes, at most {PICTURE_MOST},")).count(), 1);
        assert!(said.contains(&format!("At most {CARDS_MOST} wait")));
        assert!(said.contains(&format!("of at most {TEXT_MOST} bytes each")));
        assert!(said.contains(&format!("At most {CLIENTS_MOST} clients are named")));
    }
}
