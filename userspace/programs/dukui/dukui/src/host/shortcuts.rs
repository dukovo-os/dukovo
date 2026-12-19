// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Global shortcuts in a window (section 9.9): the commands the app
//! proposed go to the platform with their labels, and a key the person
//! presses anywhere reaches the command as the person's own.

use dukui_platform::{Platform, Shortcut};

use super::WindowHost;
use crate::global_shortcuts::Answer;
use crate::log;
use crate::origin::Origin;

impl<P: Platform> WindowHost<P> {
    /// Proposes each command the app proposed since the last time, with
    /// its label in the person's language.
    pub(super) fn propose_shortcuts(&mut self) {
        for unsent in self.runtime.shortcuts.take_unsent() {
            let label = self.tree.env().label(&*unsent.label);
            if let Err(error) = self.platform.propose_shortcut(unsent.id, &label, unsent.key) {
                log::info(format_args!("{} cannot be proposed as a shortcut: {error}", unsent.id));
            }
        }
    }

    /// Takes in what the platform told of a shortcut: its answer, or a
    /// press, which runs the command as the person's.
    pub(super) fn global_shortcut(&mut self, told: Shortcut) {
        let reached = match told {
            Shortcut::Has { command, key } => {
                self.runtime.shortcuts.answered(&command, Answer::Key(key));
                return;
            }
            Shortcut::Lacks { command, why } => {
                self.runtime.shortcuts.answered(&command, Answer::None(why));
                return;
            }
            Shortcut::Pressed(command) => self.runtime.shortcuts.pressed(&command),
            Shortcut::Released(command) => self.runtime.shortcuts.released(&command),
        };
        let Some((to, command)) = reached else { return };
        // The window server tells only of keys the person pressed, but
        // not to this window, which may be in the back: windowd holds a
        // copy or a paste to the window with the keyboard, so the press
        // is not counted as the window's input.
        let state = self.runtime.state_at(to, &*command);
        if state.is_some_and(|state| !state.is_available()) {
            return;
        }
        self.runtime.send(to, command, Origin::Person);
        let ran = self.runtime.run_batch();
        self.show_view(ran);
    }
}
