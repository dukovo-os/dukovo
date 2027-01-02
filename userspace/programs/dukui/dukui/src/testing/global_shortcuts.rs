// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Global shortcuts of a test app (section 23.2 of the design): the
//! person's press of a key that works from anywhere, and what the window
//! server decided of a command's key. A button of the app's in Settings (ADR
//! 1273) comes the same way.
//!
//! The platform with no screen gives every proposed key as it was
//! proposed, unless a test says the window server keeps it or the person
//! chose another, so a test reads the key a command ended up with and
//! presses it.

use super::TestApp;
use crate::global_shortcuts::Answer;

impl TestApp {
    /// Presses `key`, a global shortcut such as `Ctrl+Alt+Space`, and lets
    /// it go, as the person does in any program, and lets the app settle.
    /// Each command that has the key runs with the person as its origin.
    ///
    /// # Panics
    ///
    /// When no command of the app has the key: it was not proposed, or the
    /// window server refused it or the person chose another.
    pub fn press_global(&mut self, key: &str) {
        self.hold_global(key);
        self.let_go_global(key);
    }

    /// Presses `key`, a global shortcut, and keeps it down, as push to
    /// talk is held: the commands that have it run, and the app settles.
    ///
    /// # Panics
    ///
    /// As [`press_global`](Self::press_global).
    pub fn hold_global(&mut self, key: &str) {
        self.settle_work();
        assert!(
            self.engine_mut().host.platform_mut().press_shortcut_key(key),
            "no command has the global shortcut {key:?}: the app must propose it with \
             `cx.global_shortcut` and the window server must give it"
        );
        self.settle_work();
    }

    /// Lets go of `key`, a global shortcut held down: the commands of a
    /// held key that have it are sent their release, and the app settles.
    ///
    /// # Panics
    ///
    /// As [`press_global`](Self::press_global).
    pub fn let_go_global(&mut self, key: &str) {
        assert!(
            self.engine_mut().host.platform_mut().release_shortcut_key(key),
            "no command has the global shortcut {key:?}"
        );
        self.settle_work();
    }

    /// Presses the button of `command` on the app's page in Settings, as
    /// `bundle.toml` names it there, and lets the app settle. The command runs
    /// with the person as its origin, if it can.
    ///
    /// # Panics
    ///
    /// When no part of the app that shows takes a command of this ID, such as
    /// one that needs a value.
    pub fn press_in_settings(&mut self, command: &str) {
        self.settle_work();
        self.engine_mut().host.platform_mut().press_in_settings(command);
        self.settle_work();
        assert!(
            !self.engine().host.is_wanted(command),
            "no part of the app that shows takes {command:?}, which a button in Settings names"
        );
    }

    /// The key the command `command` has as a global shortcut, after the
    /// app settled; `None` when it has none, whether it was refused or
    /// never proposed.
    pub fn global_shortcut_key(&mut self, command: &str) -> Option<String> {
        self.settle_work();
        match self.engine().host.runtime().shortcuts.answer(command) {
            Answer::Key(key) => Some(key),
            Answer::Waiting | Answer::None(_) => None,
        }
    }

    /// The window server keeps `key` for itself, as it keeps the keys of
    /// the desktop: the proposals of it that come after are refused.
    pub fn keep_global_key(&mut self, key: &str) {
        self.start();
        self.engine_mut().host.platform_mut().keep_shortcut_key(key);
    }

    /// The person chose `key` for `command` in place of the key the app
    /// proposed, and the app settles.
    pub fn choose_global_key(&mut self, command: &str, key: &str) {
        self.settle_work();
        self.engine_mut().host.platform_mut().choose_shortcut_key(command, key);
        self.settle_work();
    }
}

#[cfg(test)]
mod tests;
