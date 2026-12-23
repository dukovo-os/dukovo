// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desk's part in a sign-in: what was open and the startup apps are
//! started quietly, one after another, once the apps are known and the
//! desktop shows. What [`Startup`](crate::startup::Startup) decides is done
//! here.

use super::*;

/// What reaches the desk of the starts at a sign-in.
#[derive(Clone, Debug, PartialEq)]
pub enum StartupCommand {
    /// The next one is due.
    Next,
    /// Open these again, which the person was asked about.
    OpenAgain(Vec<String>),
    /// Have "Open my apps again" on or off.
    Keep(bool),
    /// The note of what is open is written, and the next one may be.
    Wrote,
}

impl Desk {
    /// Lines up what a sign-in starts, once the apps are known and the
    /// desktop shows.
    pub(super) fn sign_in(&mut self) {
        if !(self.apps_listed && self.own_listed && self.shows()) {
            return;
        }
        let Some(found) = self.startup.found() else { return };
        let session = self.preferences.desktop().session.clone();
        // A window server that started again is no sign-in.
        let most = if found.signed_in { APPS_MOST } else { 0 };
        let apps: Vec<&str> = session.starts().take(most).collect();
        let open: Vec<String> =
            found.open.into_iter().filter(|id| self.apps.get(id).is_some()).collect();
        let open = if session.open_again { open } else { Vec::new() };
        if found.crashed && !open.is_empty() {
            self.startup.line_up(&[], &apps);
            self.said = Some(Said::OpenAgain(open));
        } else {
            self.startup.line_up(&open, &apps);
        }
    }

    /// Starts `id` behind the windows. One that is gone or may not be
    /// started is passed over without a word to the person.
    fn start_quietly(&mut self, id: &str, cx: &mut ModelCx<Desk>) {
        if self.apps.get(id).is_none() {
            return;
        }
        self.launched = self.launched.wrapping_add(1);
        match self.request(id, None, How::Quiet) {
            Ok(request) => cx.ask_shell(request),
            Err(why) => log::say(&format!("{id} did not start at sign-in: {why}")),
        }
    }

    /// Notes which launchers have windows.
    pub(super) fn note_open(&mut self) {
        let open: Vec<String> = self
            .list
            .windows
            .iter()
            .filter(|window| !window.elevated)
            .filter_map(|window| window.launcher.clone())
            .filter(|id| self.apps.get(id).is_some())
            .collect();
        self.startup.windows(open, self.now);
    }

    /// The window server told how the session is: whether it signs out is
    /// its word alone, as a sign-out may come from the secure screen and be
    /// canceled on the window server's own sheet.
    pub(super) fn session_leaves(&mut self, leaves: bool) {
        if leaves {
            self.startup.leave();
        } else {
            self.startup.stay();
        }
    }

    /// Has what is to be noted written, on a thread of its own.
    pub(super) fn write_startup(&mut self, cx: &mut ModelCx<Desk>) {
        if let Some(writing) = self.startup.next_write() {
            let wrote = |()| DeskCommand::Startup(StartupCommand::Wrote);
            cx.spawn_blocking(move || writing.write(), wrote);
        }
    }

    pub(super) fn startup_command(&mut self, command: StartupCommand, cx: &mut ModelCx<Desk>) {
        match command {
            StartupCommand::Next => {
                if let Some(id) = self.startup.next(self.now) {
                    self.start_quietly(&id, cx);
                }
            }
            StartupCommand::OpenAgain(open) => self.startup.line_up(&open, &[]),
            StartupCommand::Wrote => self.startup.wrote(),
            StartupCommand::Keep(on) => {
                let done = self.preferences.set_open_again(on);
                self.changed(done, cx);
            }
        }
    }
}
