// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_terminal_pane_v1`: the system's Terminal in a place of an app's
//! window (ADR 1476, `protocols/dukovo-terminal-pane-v1.xml`).

use wayland_backend::protocol::ArgumentType::{Fd, Int, NewId, Object, Str, Uint};
use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

use crate::WL_SURFACE;

/// How many panes a program has at the most. Each has a program of its own
/// behind it.
pub const PANES_MOST: usize = 16;

/// How many bytes the path of a folder has at the most: as many as that of
/// a folder that the system starts a program in.
pub const FOLDER_MOST: usize = 1024;

/// How many bytes a line has at the most. One message holds it.
pub const LINE_MOST: usize = 1024;

/// The least width and height of a place that a Terminal shows in: some
/// forty columns and a few rows of text, which a person can tell from a
/// stripe, with the title bar over them.
pub const LEAST: (i32, i32) = (320, 120);

const fn message(name: &'static str, signature: &'static [ArgumentType]) -> MessageDesc {
    MessageDesc {
        name,
        signature,
        since: 1,
        is_destructor: false,
        child_interface: None,
        arg_interfaces: &[],
    }
}

/// The request `destroy`, the first of both interfaces.
const DESTROY_MESSAGE: MessageDesc = MessageDesc { is_destructor: true, ..message("destroy", &[]) };

/// `dukovo_terminal_panes_v1`: the global a program binds to make panes.
pub static PANES: Interface = Interface {
    name: "dukovo_terminal_panes_v1",
    version: 1,
    requests: &[
        DESTROY_MESSAGE,
        MessageDesc {
            child_interface: Some(&PANE),
            arg_interfaces: &[&WL_SURFACE],
            ..message("pane", &[NewId, Object(AllowNull::No)])
        },
    ],
    events: &[],
    c_ptr: None,
};

/// `dukovo_terminal_pane_v1`: one Terminal in a window of an app.
pub static PANE: Interface = Interface {
    name: "dukovo_terminal_pane_v1",
    version: 1,
    requests: &[
        DESTROY_MESSAGE,
        message("open", &[Str(AllowNull::No), Fd, Uint]),
        message("place", &[Int, Int, Int, Int]),
        message("line", &[Uint, Str(AllowNull::No), Uint]),
        message("take_back", &[Uint]),
    ],
    events: &[
        message("state", &[Uint]),
        message("answer", &[Uint, Uint]),
        message("command_ended", &[]),
        message("closed_by_person", &[]),
    ],
    c_ptr: None,
};

/// What there is of a pane's Terminal: the numbers of the event `state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum State {
    /// There is none, or it ended.
    Closed = 0,
    /// It starts.
    Opening = 1,
    /// It shows in its place.
    Shown = 2,
    /// It goes on and does not show.
    PutAway = 3,
    /// The person gave it a window of its own.
    OwnWindow = 4,
    /// Nothing the person did led to this, or another one starts.
    NotNow = 5,
    /// The app has not the permission.
    NotAllowed = 6,
    /// The folder is not one that a Terminal opens in.
    NoFolder = 7,
    /// The system could not start it.
    Failed = 8,
}

impl State {
    /// Every state.
    pub const ALL: [State; 9] = [
        State::Closed,
        State::Opening,
        State::Shown,
        State::PutAway,
        State::OwnWindow,
        State::NotNow,
        State::NotAllowed,
        State::NoFolder,
        State::Failed,
    ];

    /// The state the number `number` stands for. One of a later version
    /// says no more than that there is no Terminal.
    pub fn of(number: u32) -> State {
        State::ALL.into_iter().find(|state| *state as u32 == number).unwrap_or(State::Failed)
    }
}

/// What became of a line: the numbers of the event `answer`. A Terminal
/// gives the first four of them too (`dukovo_pane_terminal_v1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Answer {
    /// It is at the prompt, and Enter runs it.
    There = 0,
    /// A command runs, or the person types.
    Busy = 1,
    /// The shell does not take this line.
    NotThisLine = 2,
    /// What runs in the tab takes no lines.
    NotThisShell = 3,
    /// Nothing the person did led to this, or none shows.
    NotNow = 4,
}

impl Answer {
    /// Those that a Terminal gives.
    pub const OF_TERMINAL: [Answer; 4] =
        [Answer::There, Answer::Busy, Answer::NotThisLine, Answer::NotThisShell];

    /// The answer the number `number` stands for.
    pub fn of(number: u32) -> Answer {
        let mut all = Answer::OF_TERMINAL.into_iter();
        all.find(|answer| *answer as u32 == number).unwrap_or(Answer::NotNow)
    }
}

/// The numbers of the requests and errors of `dukovo_terminal_panes_v1`.
pub mod panes {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `pane`: the new object, the window's surface.
    pub const PANE: u16 = 1;
    /// The error `too_many`.
    pub const TOO_MANY: u32 = 0;
}

/// The numbers of the requests, events and errors of
/// `dukovo_terminal_pane_v1`.
pub mod pane {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `open`: the folder's path, the folder, the event's serial.
    pub const OPEN: u16 = 1;
    /// The request `place`: its corner, its width and height.
    pub const PLACE: u16 = 2;
    /// The request `line`: the line's number, its text, the event's serial.
    pub const LINE: u16 = 3;
    /// The request `take_back`: the event's serial.
    pub const TAKE_BACK: u16 = 4;
    /// The event `state`: what there is of it.
    pub const STATE: u16 = 0;
    /// The event `answer`: the line's number, what became of it.
    pub const ANSWER: u16 = 1;
    /// The event `command_ended`.
    pub const COMMAND_ENDED: u16 = 2;
    /// The event `closed_by_person`.
    pub const CLOSED_BY_PERSON: u16 = 3;
    /// The error `bad_text`.
    pub const BAD_TEXT: u32 = 0;
    /// The error `bad_place`.
    pub const BAD_PLACE: u32 = 1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-terminal-pane-v1.xml");

    #[test]
    fn the_tables_are_the_xml() {
        let entries = [
            ("error.bad_text", pane::BAD_TEXT),
            ("error.bad_place", pane::BAD_PLACE),
            ("state.closed", State::Closed as u32),
            ("state.opening", State::Opening as u32),
            ("state.shown", State::Shown as u32),
            ("state.put_away", State::PutAway as u32),
            ("state.own_window", State::OwnWindow as u32),
            ("state.not_now", State::NotNow as u32),
            ("state.not_allowed", State::NotAllowed as u32),
            ("state.no_folder", State::NoFolder as u32),
            ("state.failed", State::Failed as u32),
            ("answer.there", Answer::There as u32),
            ("answer.busy", Answer::Busy as u32),
            ("answer.not_this_line", Answer::NotThisLine as u32),
            ("answer.not_this_shell", Answer::NotThisShell as u32),
            ("answer.not_now", Answer::NotNow as u32),
        ];
        let written = vec![
            xml::written(&PANES, &[("error.too_many", panes::TOO_MANY)]),
            xml::written(&PANE, &entries),
        ];
        assert_eq!(written, xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let name = |place: u16, of: &[MessageDesc]| of[usize::from(place)].name;
        assert_eq!(name(panes::DESTROY, PANES.requests), "destroy");
        assert_eq!(name(panes::PANE, PANES.requests), "pane");
        assert_eq!(name(pane::DESTROY, PANE.requests), "destroy");
        assert_eq!(name(pane::OPEN, PANE.requests), "open");
        assert_eq!(name(pane::PLACE, PANE.requests), "place");
        assert_eq!(name(pane::LINE, PANE.requests), "line");
        assert_eq!(name(pane::TAKE_BACK, PANE.requests), "take_back");
        assert_eq!(name(pane::STATE, PANE.events), "state");
        assert_eq!(name(pane::ANSWER, PANE.events), "answer");
        assert_eq!(name(pane::COMMAND_ENDED, PANE.events), "command_ended");
        assert_eq!(name(pane::CLOSED_BY_PERSON, PANE.events), "closed_by_person");
    }

    #[test]
    fn a_number_reads_as_what_it_was_and_a_later_one_gives_nothing() {
        for state in State::ALL {
            assert_eq!(State::of(state as u32), state);
        }
        for answer in Answer::OF_TERMINAL {
            assert_eq!(Answer::of(answer as u32), answer);
        }
        assert_eq!((State::of(99), Answer::of(99)), (State::Failed, Answer::NotNow));
    }

    #[test]
    fn the_xml_says_the_bounds() {
        let (width, height) = LEAST;
        assert!(XML.contains(&format!("more than {PANES_MOST} panes")));
        assert!(XML.contains(&format!("absolute and at most {FOLDER_MOST} bytes")));
        assert!(XML.contains(&format!("The line, at most {LINE_MOST} bytes")));
        assert!(XML.contains(&format!("less than {width} by {height} is left")));
    }
}
