// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What becomes of a Terminal and of its pane over time: what the app is told,
//! and that the Terminal goes on where the app does not.

use manifest::bundle::permissions::at_use::Kind;
use smithay::desktop::Window;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::backend::protocol::Argument;
use window_protocols::pane_terminal::{Why, object};
use window_protocols::terminal_pane::{State, pane};

use super::{HINTS_APART_NS, SAYS_WITHIN_NS, Terminal, Wait};
use crate::log;
use crate::shell::Shell;

impl Shell {
    /// The pane at `at` has no Terminal any more, for the reason `why`. One
    /// that has a window says what becomes of it.
    fn terminal_leaves(&mut self, at: usize, why: Why) {
        let Some(mut terminal) = self.terminals.take(at) else { return };
        // One that has a frame of its own already goes on in that.
        let own = terminal.window(self).is_some_and(|window| !self.windows.in_pane(&window));
        let why = if own { Why::OwnWindow } else { why };
        if let Some(object) = &terminal.object {
            self.terminals.tell(object, object::LEFT, [Argument::Uint(why as u32)]);
        }
        if own {
            return;
        }
        self.leaves_its_pane(&terminal);
        if terminal.surface.is_some() {
            terminal.wait = Wait::of(SAYS_WITHIN_NS);
            self.terminals.left.push(terminal);
        }
    }

    /// The window of `terminal`, if there is one in a pane, lies in none.
    pub(super) fn leaves_its_pane(&mut self, terminal: &Terminal) {
        if let Some(window) = terminal.window(self)
            && self.windows.in_pane(&window)
        {
            self.windows.leave_pane(&window);
            self.changed.windows = true;
        }
    }

    /// Lets go of the Terminals whose apps are gone or may have none, gives
    /// what lies in no window any more a frame of its own, and tells the apps
    /// what became of theirs.
    pub fn settle_terminals(&mut self) {
        for at in 0..self.terminals.panes.len() {
            let pane = &self.terminals.panes[at];
            let has_one = pane.terminal.is_some();
            let is_gone = self.windows.of_surface(&pane.surface).is_none();
            let may = has_one && self.permissions.may(pane.process, Kind::Terminal);
            if has_one && is_gone {
                self.terminal_leaves(at, Why::Closed);
            } else if has_one && !may {
                self.terminal_leaves(at, Why::NotAllowed);
                self.terminals.say(at, State::NotAllowed);
            }
            self.terminal_is_told_of(at);
        }
        for window in self.windows.in_no_pane() {
            let left = &self.terminals.left;
            if !left.iter().any(|its| its.window(self).as_ref() == Some(&window)) {
                self.terminal_goes_on(&window);
            }
        }
    }

    /// Tells the app of the pane at `at` what there is of it, if that is not
    /// what it was told last.
    fn terminal_is_told_of(&mut self, at: usize) {
        let pane = &self.terminals.panes[at];
        let window = pane.terminal.as_ref().map(|terminal| terminal.window(self));
        let state = match &window {
            None => State::Closed,
            Some(None) => State::Opening,
            Some(Some(window)) if !self.windows.in_pane(window) => State::OwnWindow,
            Some(Some(window)) if self.windows.is_put_away(window) => State::PutAway,
            Some(Some(_)) => State::Shown,
        };
        // Why there is none was said as it came to that.
        let is_none = |state: State| {
            !matches!(state, State::Opening | State::Shown | State::PutAway | State::OwnWindow)
        };
        let same = pane.said == state || is_none(pane.said) && is_none(state);
        let closed = window.flatten().is_some_and(|window| self.windows.is_closed_pane(&window));
        if closed && !pane.said_closed {
            self.terminals.tell(&self.terminals.panes[at].id, pane::CLOSED_BY_PERSON, []);
        }
        self.terminals.panes[at].said_closed = closed;
        if !same {
            self.terminals.say(at, state);
        }
    }

    /// `window` is the window of a Terminal that goes on with no app: it has a
    /// frame of its own, and the keyboard if the person worked in it last. What
    /// they typed for the app as that went is for no shell.
    fn terminal_goes_on(&mut self, window: &Window) {
        let has_keys = self.worked_last_in(window);
        self.windows.take_from_pane(window);
        if has_keys {
            self.work_in(Some(window));
        }
        self.changed.windows = true;
    }

    /// It is `now_ns`: does what was waited for. Returns whether that was
    /// anything.
    pub fn terminals_tick(&mut self, now_ns: u64) -> bool {
        if self.terminals.due(now_ns).is_none_or(|due| due > now_ns) {
            return false;
        }
        let is_over = |its: &Terminal| its.surface.is_none() && its.wait.is_over(now_ns);
        for at in 0..self.terminals.panes.len() {
            if self.terminals.panes[at].terminal.as_ref().is_some_and(is_over) {
                log::say("a terminal that was started for an app showed no window in time");
                self.terminals.take(at);
                self.terminals.say(at, State::Failed);
            }
            let pane = &mut self.terminals.panes[at];
            if pane.owes && pane.told.is_none_or(|told| told.is_over(now_ns)) {
                let mut told = Wait::of(HINTS_APART_NS);
                told.until(now_ns);
                (pane.owes, pane.told) = (false, Some(told));
                let id = pane.id.clone();
                self.terminals.tell(&id, pane::COMMAND_ENDED, []);
            }
        }
        let left = &mut self.terminals.left;
        let over: Vec<Terminal> = left.extract_if(.., |its| its.wait.is_over(now_ns)).collect();
        let windows: Vec<Window> = over.iter().filter_map(|its| its.window(self)).collect();
        for window in windows {
            self.terminal_goes_on(&window);
        }
        true
    }

    /// The pane `id` is gone, or its app is.
    pub(super) fn terminal_pane_gone(&mut self, id: &ObjectId) {
        if let Some(at) = self.terminals.panes.iter().position(|pane| pane.id == *id) {
            self.terminal_leaves(at, Why::Closed);
            self.terminals.panes.remove(at);
        }
    }
}
