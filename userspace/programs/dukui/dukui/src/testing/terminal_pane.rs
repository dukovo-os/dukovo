// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The system's Terminal in a test's window: one that opens when the app asks
//! for it and may, and what the person does there.
//!
//! It keeps the window server's rules ([`TestApp::terminal_shows`]) and runs
//! nothing: the app under test reads no more of it than on a Dukovo, and the
//! test says when a command has ended.

use std::collections::BTreeMap;

use dukui_platform::Event;
use dukui_platform::headless::Pane;
use dukui_platform::terminal_pane::{Answer, Placed, State, Told};

use super::TestApp;
use super::app::Engine;
use crate::host::WindowHost;
use crate::terminal_pane::LaidLine;

/// The Terminals of a test's window server.
#[derive(Default)]
pub(super) struct Terminals {
    /// What there is of each, by its place among the panes that the app
    /// opened.
    of: BTreeMap<usize, Terminal>,
    /// The one that the app opened last, which a test's person acts in.
    last: Option<usize>,
    /// What the prompt does with the next lines.
    meets: Option<LaidLine>,
    /// The lines that are at a prompt, or were.
    lines: Vec<String>,
}

/// One of them.
struct Terminal {
    pane: u32,
    state: State,
    /// How often the app opened it, and asked for it back.
    opened: usize,
    taken_back: usize,
}

impl Engine {
    fn tell_of_pane(&mut self, pane: u32, told: Told) {
        self.host.platform_mut().push(Event::Pane { pane, told });
    }

    /// Plays the Terminals: answers what the app asked of them. Returns
    /// whether the app is to turn again for an answer.
    pub(super) fn play_terminals(&mut self) -> bool {
        let panes: Vec<Pane> = self.host.platform_mut().panes().to_vec();
        let mut told = Vec::new();
        // What the app asks in one turn is of one command, and what the person
        // did leads to one Terminal, one line or one that comes back.
        let mut led = false;
        for (at, pane) in panes.iter().enumerate().filter(|(_, pane)| !pane.is_gone()) {
            let is_in_sight = self.place_of_pane(pane.number).is_some();
            let fresh =
                Terminal { pane: pane.number, state: State::Closed, opened: 0, taken_back: 0 };
            let terminal = self.terminals.of.entry(at).or_insert(fresh);
            if terminal.opened < pane.opened.len() {
                terminal.opened = pane.opened.len();
                let opens = terminal.state == State::Closed;
                if opens && std::mem::replace(&mut led, true) {
                    told.push((pane.number, Told::State(State::NotNow)));
                    continue;
                }
                self.terminals.last = Some(at);
                if opens {
                    terminal.state = State::Shown;
                    told.push((pane.number, Told::State(State::Opening)));
                }
                told.push((pane.number, Told::State(terminal.state)));
            }
            if terminal.taken_back < pane.taken_back {
                terminal.taken_back = pane.taken_back;
                if !std::mem::replace(&mut led, true) {
                    terminal.state = State::Shown;
                    told.push((pane.number, Told::State(State::Shown)));
                }
            }
            for (number, line) in self.host.platform_mut().take_pane_lines(pane.number) {
                let answer = match self.terminals.meets {
                    _ if !is_in_sight || std::mem::replace(&mut led, true) => Answer::NotNow,
                    None | Some(LaidLine::There) => {
                        self.terminals.lines.push(line);
                        Answer::There
                    }
                    Some(LaidLine::Busy) => Answer::Busy,
                    Some(LaidLine::NotThisLine) => Answer::NotThisLine,
                    Some(LaidLine::NotThisShell) => Answer::NotThisShell,
                    Some(LaidLine::NotNow) => Answer::NotNow,
                };
                told.push((pane.number, Told::Answer(number, answer)));
            }
        }
        let any = !told.is_empty();
        for (pane, told) in told {
            self.tell_of_pane(pane, told);
        }
        any
    }

    /// The window server ended: what ran in the app's panes has windows of its
    /// own.
    pub(super) fn forget_terminals(&mut self) {
        self.terminals.of.clear();
        self.terminals.last = None;
    }

    /// Where the pane `pane` shows, if it does.
    fn place_of_pane(&self, pane: u32) -> Option<[i32; 4]> {
        let held = self.host.platform().panes().iter().any(|it| it.number == pane && !it.is_gone());
        let places = self.host.windows().iter().flat_map(WindowHost::pane_places);
        let place = places.filter(|(known, _)| *known == pane).map(|(_, place)| place).next()?;
        (held && place != Placed::AWAY).then_some(place)
    }

    /// The Terminal that the app opened last, where it has the state `state`.
    fn last_terminal(&mut self, states: &[State]) -> Option<&mut Terminal> {
        let terminal = self.terminals.of.get_mut(&self.terminals.last?)?;
        states.contains(&terminal.state).then_some(terminal)
    }
}

impl TestApp {
    /// Whether the system's Terminal shows in the app's window: the app opened
    /// one and may, and its [`terminal_pane`](crate::terminal_pane) is in
    /// sight and large enough. A test's opens as soon as the app asks. Of
    /// several it is the one that was opened last, as in all that the person
    /// does there.
    ///
    /// The person is asked first whether the app may show one, which
    /// [`TestApp::answer_permission`] or [`TestApp::when_asked`] answers.
    ///
    /// ```
    /// # use dukui::prelude::*;
    /// # use dukui::testing::{Role, TestApp};
    /// # fn test(app: &mut TestApp) {
    /// app.when_asked(PermissionKind::Terminal, PermissionState::Granted);
    /// app.click(Role::Button, "Terminal");
    /// assert!(app.terminal_shows());
    /// app.click(Role::Button, "Build");
    /// assert_eq!(app.terminal_lines(), ["make"]);
    /// app.command_ended();
    /// # }
    /// ```
    pub fn terminal_shows(&mut self) -> bool {
        self.settle();
        let engine = self.engine_mut();
        let shown = engine.last_terminal(&[State::Shown]).map(|terminal| terminal.pane);
        shown.is_some_and(|pane| engine.place_of_pane(pane).is_some())
    }

    /// The lines that the app put at a prompt, in order, run or not.
    pub fn terminal_lines(&mut self) -> Vec<String> {
        self.settle();
        self.engine_mut().terminals.lines.clone()
    }

    /// Has the lines that the app puts at a prompt from now on meet this, such
    /// as [`LaidLine::Busy`]. Without this they are there, in a Terminal that
    /// is in sight, one for each command of the person's.
    pub fn set_terminal_prompt(&mut self, meets: LaidLine) {
        self.start();
        self.engine_mut().terminals.meets = Some(meets);
    }

    /// A command that the person ran in the Terminal has ended. Of one in a
    /// window of its own the app hears nothing.
    ///
    /// # Panics
    ///
    /// If the app has no Terminal.
    #[track_caller]
    pub fn command_ended(&mut self) {
        self.settle();
        if self.engine_mut().last_terminal(&[State::OwnWindow]).is_none() {
            self.terminal_tells(&[State::Shown], None, Told::CommandEnded);
        }
    }

    /// The person presses "Close" on the Terminal. What runs there goes on.
    ///
    /// # Panics
    ///
    /// If no Terminal is in the app's window.
    #[track_caller]
    pub fn close_terminal(&mut self) {
        self.terminal_tells(&[State::Shown], None, Told::ClosedByPerson);
    }

    /// The person gives the Terminal a window of its own, by "Own window".
    ///
    /// # Panics
    ///
    /// If no Terminal is in the app's window.
    #[track_caller]
    pub fn terminal_leaves(&mut self) {
        let own = State::OwnWindow;
        self.terminal_tells(&[State::Shown], Some(own), Told::State(own));
    }

    /// The shell in the Terminal ends, as when the person types `exit`.
    ///
    /// # Panics
    ///
    /// If the app has no Terminal.
    #[track_caller]
    pub fn terminal_ends(&mut self) {
        let states = [State::Shown, State::OwnWindow];
        self.terminal_tells(&states, Some(State::Closed), Told::State(State::Closed));
    }

    /// Whether the system shows Terminal in the windows of apps, which a
    /// test's does otherwise. One that does not gives
    /// [`CannotOpen::NotHere`](crate::CannotOpen::NotHere).
    pub fn set_shows_terminals(&mut self, shows: bool) {
        self.start();
        self.engine_mut().host.platform_mut().set_shows_terminals(shows);
    }

    #[track_caller]
    fn terminal_tells(&mut self, states: &[State], becomes: Option<State>, told: Told) {
        self.settle();
        let engine = self.engine_mut();
        let Some(terminal) = engine.last_terminal(states) else {
            panic!("the app has no Terminal there: it opened none, or may not")
        };
        terminal.state = becomes.unwrap_or(terminal.state);
        let pane = terminal.pane;
        engine.tell_of_pane(pane, told);
        self.settle();
    }
}

#[cfg(test)]
impl TestApp {
    /// The panes that the app opened, in order.
    pub(crate) fn panes_opened(&mut self) -> Vec<Pane> {
        self.settle();
        self.engine_mut().host.platform_mut().panes().to_vec()
    }

    /// The window server says `state` of the Terminal that was opened last, as
    /// it does when its word and an act of the person's or the app's cross.
    pub(crate) fn terminal_says(&mut self, state: State) {
        let states = [State::Closed, State::Opening, State::Shown, State::OwnWindow];
        self.terminal_tells(&states, None, Told::State(state));
    }

    /// Where the Terminal that was opened last shows, in the window's points.
    pub(crate) fn terminal_place(&mut self) -> Option<[i32; 4]> {
        self.settle();
        let engine = self.engine();
        engine.place_of_pane(engine.terminals.of.get(&engine.terminals.last?)?.pane)
    }
}
