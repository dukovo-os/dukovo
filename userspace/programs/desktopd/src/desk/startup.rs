// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desk's part in a sign-in: what was open and the startup apps are
//! started quietly, one after another, once the apps are known and the
//! desktop shows. What [`Startup`](crate::startup::Startup) decides is done
//! here.

use launchers::ways::AT_SIGN_IN;

use super::*;
use crate::startup::Next;

/// What reaches the desk of the starts at a sign-in.
#[derive(Clone, Debug, PartialEq)]
pub enum StartupCommand {
    /// The next one is due.
    Next,
    /// The apps that were open have had their time to come back to a window
    /// server that started again.
    Returned,
    /// Open these again, which the person was asked about.
    OpenAgain(Vec<String>),
    /// Have "Open my apps again" on or off.
    Keep(bool),
    /// The note of what is open is written, and the next one may be.
    Wrote,
}

/// Takes the apps that have a window in `list` out of `open`.
fn leave_out(open: &mut Vec<String>, list: &ShellList) {
    open.retain(|id| list.windows.iter().all(|window| window.launcher.as_ref() != Some(id)));
}

impl Desk {
    /// Lines up what a sign-in starts, once the apps are known and the
    /// desktop shows. After a window server started again it waits for the
    /// apps that come back by themselves, or the question would name them for
    /// a moment.
    pub(super) fn sign_in(&mut self) {
        if !(self.own_listed && self.shows()) || self.startup.returns() {
            return;
        }
        if !self.apps_listed {
            if self.list_late {
                self.start_known();
            }
            return;
        }
        let Some(found) = self.startup.found() else { return };
        let session = self.preferences.desktop().session.clone();
        // A window server that started again is no sign-in.
        let most = if found.signed_in { APPS_MOST } else { 0 };
        let starts = session.starts().take(most);
        let apps: Vec<String> =
            starts.filter_map(|said| self.apps.id_of(said)).map(str::to_owned).collect();
        let apps: Vec<&str> = apps.iter().map(String::as_str).collect();
        let open: Vec<String> =
            found.open.into_iter().filter(|id| self.apps.get(id).is_some()).collect();
        let mut open = if session.open_again { open } else { Vec::new() };
        if found.crashed {
            leave_out(&mut open, &self.list);
        }
        if found.crashed && !open.is_empty() {
            self.startup.line_up(&[], &apps);
            self.said = Some(Said::OpenAgain(open));
        } else {
            self.startup.line_up(&open, &apps);
        }
    }

    /// Lines up the startup apps that are known while bundled has not listed
    /// its own, which are lined up with the rest once it has.
    fn start_known(&mut self) {
        if !self.startup.waits_with().is_some_and(|found| found.signed_in) {
            return;
        }
        let session = &self.preferences.desktop().session;
        let known: Vec<&str> =
            session.starts().take(APPS_MOST).filter_map(|said| self.apps.id_of(said)).collect();
        self.startup.line_up(&[], &known);
    }

    /// Starts `next` behind the windows, an installed app that starts by
    /// itself in the way that its manifest has for that. One that is gone or
    /// may not be started is passed over without a word to the person.
    fn start_quietly(&mut self, next: &Next, cx: &mut ModelCx<Desk>) {
        let Next { id, by_itself } = next;
        let Some(app) = self.apps.get(id) else { return };
        let is_installed = app.own.is_none() && id.contains('/');
        let way = (*by_itself && is_installed).then(|| AT_SIGN_IN.to_owned());
        self.launched = self.launched.wrapping_add(1);
        match self.request(id, way, None, How::Quiet) {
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

    /// Takes the apps that have windows out of the question what to open
    /// again, also while it waits behind another notice. It goes with the last
    /// of them.
    pub(super) fn answer_by_windows(&mut self) {
        let list = &self.list;
        let left = |open: &mut Vec<String>| {
            leave_out(open, list);
            !open.is_empty()
        };
        self.said.take_if(|said| match said {
            Said::OpenAgain(open) => !left(open),
            _ => false,
        });
        self.unanswered.take_if(|open| !left(open));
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
                if let Some(next) = self.startup.next(self.now) {
                    self.start_quietly(&next, cx);
                }
            }
            StartupCommand::Returned => self.startup.returned(),
            StartupCommand::OpenAgain(mut open) => {
                // One may have come back as the button went down.
                leave_out(&mut open, &self.list);
                self.startup.line_up(&open, &[]);
            }
            StartupCommand::Wrote => self.startup.wrote(),
            StartupCommand::Keep(on) => {
                let done = self.preferences.set_open_again(on);
                self.changed(done, cx);
            }
        }
    }
}
