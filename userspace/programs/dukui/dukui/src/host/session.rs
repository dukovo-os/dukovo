// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The session ending, and a restart for an update (sections 7.6, 18.2
//! and 21.3 of the design).
//!
//! As the person signs out the app saves its windows, sends each its
//! Close command as the person's close does, and once its writes are done
//! says which windows still hold unsaved work, then that it is done
//! (`dukovo_session_v1`). A sign-out nothing may hold saves and writes,
//! and closes nothing. A restart for an update saves and closes the same
//! way. It waits while a window asks what to do with unsaved work, and
//! goes on once the last window closed: the app ends, and
//! [`AppHost::starts_again`] says that the program is to start again. A
//! window that stays open and asks nothing ends the restart: the person
//! canceled it. What a window asks, and whether it holds unsaved work, is
//! read from the view its last command left, not from what has shown: a
//! dialog opens with a frame that may come after the last write is done,
//! and a hidden window's changed view is built for this alone.
//!
//! From the moment either begins, the list of windows to open again is
//! what the windows held then, so that one which closed for it comes back.
//! A sign-out the person cancels ends that, and the windows still open are
//! saved as they are. When an app holds a sign-out it should not, look in
//! its log, and for a window whose view says `.edited(true)`.

use dukui_platform::Platform;

use super::keys::Reached;
use super::menus::reaches;
use super::notices::Answer;
use super::{AppHost, Common, WindowHost};
use crate::element::Node;
use crate::{Standard, context, log};

/// Why the app's windows are closing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    SignOut { serial: u32, forced: bool },
    Restart,
}

/// A sign-out or a restart that has begun.
struct Closing {
    why: Why,
    /// How many windows were open when their list was saved.
    saved: usize,
    /// Whether the app said how it went.
    said: bool,
}

/// What the app host keeps of the session's end and of a restart.
#[derive(Default)]
pub(super) struct Session {
    closing: Option<Closing>,
    /// Whether the program starts again once the app has ended.
    again: bool,
}

impl Session {
    /// Whether a window closed since the list of a sign-out or a restart
    /// that still runs was saved, with `open` windows left: that list is
    /// not to be replaced.
    pub(super) fn closed_some(&self, open: usize) -> bool {
        self.closing.as_ref().is_some_and(|closing| open < closing.saved)
    }

    /// Whether the windows are closing for a sign-out or a restart, so
    /// that the saved list stands.
    pub(super) fn is_closing(&self) -> bool {
        self.closing.is_some()
    }

    /// The app is ending: it starts again if it was closing its windows
    /// for that.
    pub(super) fn ending(&mut self) {
        self.again |= self.closing.as_ref().is_some_and(|closing| closing.why == Why::Restart);
    }
}

impl<P: Platform> AppHost<P> {
    /// The session is signing out.
    pub(super) fn signing_out(&mut self, serial: u32, forced: bool) {
        self.begin_closing(Why::SignOut { serial, forced });
        if !forced {
            self.close_every_window();
        }
    }

    /// The person canceled the sign-out of `serial`: the windows still
    /// open are saved as they are, and the app goes on.
    pub(super) fn sign_out_canceled(&mut self, serial: u32) {
        let canceled = self.session.closing.as_ref().is_some_and(
            |closing| matches!(closing.why, Why::SignOut { serial: its, .. } if its == serial),
        );
        if canceled {
            self.go_on();
        }
    }

    /// A new window server is there: a sign-out the last one told of is
    /// over.
    pub(super) fn session_again(&mut self) {
        if let Some(Closing { why: Why::SignOut { .. }, .. }) = self.session.closing {
            self.go_on();
        }
    }

    /// Restarts the app for the update installed, as the person asked.
    pub(super) fn restart(&mut self) {
        // A sign-out ends the app anyway.
        if self.session.closing.is_some() {
            return;
        }
        self.begin_closing(Why::Restart);
        self.close_every_window();
    }

    fn begin_closing(&mut self, why: Why) {
        let open = self.open_count();
        let kept = self.session.closed_some(open);
        self.save_for_sign_out();
        let saved = match &self.session.closing {
            Some(closing) if kept => closing.saved,
            _ => open,
        };
        self.session.closing = Some(Closing { why, saved, said: false });
        self.app.runtime.hurry_writes(true);
    }

    fn go_on(&mut self) {
        if self.session.closing.take().is_some_and(|closing| closing.said) {
            self.note_run();
        }
        self.app.runtime.hurry_writes(false);
        self.save_soon();
    }

    /// Sends every window its Close command, as the person's close does.
    /// The one used last is asked last, so that it stays the one used
    /// last.
    pub(super) fn close_every_window(&mut self) {
        context::set_ending(true);
        for index in self.by_use() {
            let window = &mut self.windows[index];
            if window.open {
                window.enter();
                window.ask_close(&mut self.app);
            }
        }
    }

    /// Says how a sign-out went once the batches have run and the writes
    /// are done, or gives up a restart that the person canceled.
    pub(super) fn turn_closing(&mut self) {
        let Some(&Closing { why, said: false, .. }) = self.session.closing.as_ref() else {
            return;
        };
        if !self.is_quiet() {
            return;
        }
        // With no window of the app's left it ends, and starts again after:
        // one open while it leaves is DukUI's own.
        let ends = self.open_count() == 0 || self.leaving.is_some();
        if why == Why::Restart && (ends || self.asks_the_person()) {
            return;
        }
        if self.read_hidden() {
            return;
        }
        match why {
            Why::SignOut { serial, forced } => {
                if !forced {
                    for window in &self.windows {
                        if window.open && window.mods.edited {
                            self.app.platform.unsaved(serial, window.id);
                        }
                    }
                }
                // The session may end as soon as it is said.
                self.end_run();
                self.app.platform.signed_out(serial);
                if let Some(closing) = &mut self.session.closing {
                    closing.said = true;
                }
            }
            Why::Restart => {
                log::info(format_args!("the app was not restarted: a window stayed open"));
                self.go_on();
            }
        }
    }

    /// Has the next turn build the hidden windows' changed views, for what
    /// they ask and say of unsaved work. Returns whether there are any.
    fn read_hidden(&mut self) -> bool {
        self.app.runtime.peek_all();
        self.behind()
    }

    /// Whether a window waits for the person's answer in a dialog, as one
    /// that asks whether to save its changes does.
    fn asks_the_person(&self) -> bool {
        self.windows.iter().any(|window| window.open && window.asks())
    }

    /// Whether a sign-out or a restart is ending the app.
    pub(super) fn is_closing(&self) -> bool {
        self.session.closing.is_some()
    }

    /// Whether nothing is left to run or to write.
    pub(super) fn is_quiet(&self) -> bool {
        self.app.runtime.writes_left() == 0 && !self.app.runtime.has_input() && !self.behind()
    }

    /// Says that a sign-out under way is done, for an app that ends
    /// without waiting longer.
    pub(super) fn say_signed_out(&mut self) {
        if let Some(Closing { why: Why::SignOut { serial, .. }, said: said @ false, .. }) =
            &mut self.session.closing
        {
            *said = true;
            let serial = *serial;
            self.app.platform.signed_out(serial);
        }
    }

    /// Whether a restart ended the app, so that the program is to start
    /// again.
    pub(crate) fn starts_again(&self) -> bool {
        self.session.again
    }
}

impl WindowHost {
    /// The person answered a notice. Restart runs the standard command,
    /// which an app may answer itself.
    pub(super) fn answer_notice<P: Platform>(&mut self, app: &mut Common<P>, answer: Answer) {
        if answer != Answer::Restart {
            return super::notices::Notices::answer(app, answer);
        }
        let Some(view) = self.view.clone() else { return };
        if let Some(found) = self.reaching(app, &view, Standard::Restart) {
            self.reach(app, &view, found);
        }
    }

    /// What a key or a menu's item of `standard` would run in the window.
    fn reaching<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
        standard: Standard,
    ) -> Option<Reached> {
        let focus = self.tree.focus().map_or_else(Vec::new, <[usize]>::to_vec);
        let reachable = self.reachable_from(app, view, &focus);
        reachable.into_iter().map(|found| found.reached).find(|found| reaches(found, standard))
    }

    /// Whether the window offers `standard`.
    #[cfg(test)]
    pub(crate) fn offers<P: Platform>(&mut self, app: &mut Common<P>, standard: Standard) -> bool {
        let view = self.view.clone();
        view.is_some_and(|view| self.reaching(app, &view, standard).is_some())
    }
}
