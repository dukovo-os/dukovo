// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Global shortcuts in a window (section 9.9): the commands the app
//! proposed go to the platform with their labels, and a key the person
//! presses anywhere reaches the command as the person's own.

use dukui_platform::{Platform, Shortcut};

use super::guard::By;
use super::{AppHost, Common, WindowHost};
use crate::command::AnyCommand;
use crate::global_shortcuts::Answer;
use crate::ids::Address;
use crate::log;

impl WindowHost {
    /// Proposes each command the app proposed since the last time, with
    /// its label in the person's language.
    pub(super) fn propose_shortcuts<P: Platform>(&mut self, app: &mut Common<P>) {
        for unsent in app.runtime.shortcuts.take_unsent() {
            let label = self.tree.env().label(&*unsent.label);
            if let Err(error) = app.platform.propose_shortcut(unsent.id, &label, unsent.key) {
                log::info(format_args!("{} cannot be proposed as a shortcut: {error}", unsent.id));
            }
        }
    }

    /// Sends `command` to `to` as a global shortcut's, if it is available.
    pub(super) fn shortcut_reached<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        (to, command): (Address, Box<dyn AnyCommand>),
    ) {
        // The window server tells only of keys the person pressed, but
        // not to this window, which may be in the back: windowd holds a
        // copy or a paste to the window with the keyboard, so the press
        // is not counted as the window's input.
        let state = app.runtime.state_at(to, &*command);
        if state.is_some_and(|state| !state.is_available()) {
            return;
        }
        self.guard.arrives(Some(By::Key));
        self.send_to(app, to, command);
        self.guard.arrives(None);
    }
}

impl<P: Platform> AppHost<P> {
    /// Takes in what the platform told of a shortcut: its answer, or a
    /// press, which runs the command as the person's, from the window of
    /// the component it goes to, or for a model from the window the
    /// person used last.
    pub(super) fn global_shortcut(&mut self, told: Shortcut) {
        let runtime = &mut self.app.runtime;
        let reached = match told {
            Shortcut::Has { command, key } => {
                return runtime.shortcuts.answered(&command, Answer::Key(key));
            }
            Shortcut::Lacks { command, why } => {
                return runtime.shortcuts.answered(&command, Answer::None(why));
            }
            Shortcut::Pressed(command) => runtime.shortcut_pressed(&command),
            Shortcut::Released(command) => runtime.shortcuts.released(&command),
            Shortcut::Run(command) => return self.wanted_from_settings(command),
        };
        let Some(reached) = reached else { return };
        let window = runtime.window_of(reached.0);
        let shown = |root| self.windows.iter().position(|w| w.open && w.root == root);
        if let Some(index) = window.and_then(shown).or_else(|| self.used_last()) {
            self.windows[index].enter();
            self.windows[index].shortcut_reached(&mut self.app, reached);
        }
    }
}
