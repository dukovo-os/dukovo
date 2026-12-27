// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What DukUI itself tells the person of the app: that its changes are not
//! being saved, that a file of its settings was damaged and set aside,
//! that its windows were not opened again, and that it was updated
//! (sections 18.2, 21.1 and 21.3 of the design).
//!
//! A newer version installed is a bar in every window, over the others,
//! until the person restarts the app or closes the bar, which keeps it
//! away for that version.
//!
//! Any other notice is an info bar at the foot of one window, the one the person
//! used last when it came. It stays until its cause is gone or the person
//! answers it, so it takes its own room and the app's view is laid out
//! above it, as `palette/layer.rs` places the window's layers. With no
//! window open it waits for one. One shows at a time.

use std::rc::Rc;

use dukui_platform::Platform;

use super::windows::AppAsk;
use super::{AppHost, Common, WindowHost};
use crate::controls::look::Emphasis;
use crate::controls::own_info_bar;
use crate::dialog::{Press, own_button};
use crate::element::{Element, IntoElement, Node};
use crate::layout::{Arrangement, arrange};
use crate::stored::store::Notice;
use crate::window::WindowId as PublicId;
use crate::{FileError, InfoKind, Reason, Text, log, row};

/// Room around the bar.
const MARGIN: f64 = 4.0;

/// Room between two buttons of the bar.
const BETWEEN: f64 = 8.0;

/// What a notice says.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Told {
    /// Stored files are not being written.
    NotSaved(FileError),
    /// A damaged file was renamed to `name`, and the copy of the day before
    /// has taken its place or the defaults have.
    SetAside { name: String, yesterday: bool },
    /// The windows of the last run did not open again, since the app quit
    /// while it was opening them.
    NotRestored,
}

/// What the person answers a notice with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// Try to write the files again.
    TryAgain,
    /// Open the windows of the last run after all.
    RestoreWindows,
    /// The person has read it.
    Seen,
    /// Restart the app, for the newer version installed.
    Restart,
    /// Close the bar of the newer version.
    DismissUpdate,
}

/// The app's notices, the first of which shows.
#[derive(Default)]
pub(super) struct Notices {
    told: Vec<Told>,
    /// The window that shows them.
    window: Option<PublicId>,
    update: Option<Update>,
}

/// A newer version of the app that is installed.
struct Update {
    version: String,
    /// Whether the person closed its bar.
    dismissed: bool,
}

impl Notices {
    /// Shows `told` after what already waits.
    pub(super) fn tell(&mut self, told: Told) {
        self.told.push(told);
    }

    /// A newer `version` of the app is installed. The same version told
    /// again changes nothing, and is no news.
    pub(super) fn updated(&mut self, version: String) -> bool {
        let new = self.update.as_ref().is_none_or(|update| update.version != version);
        if new {
            self.update = Some(Update { version, dismissed: false });
        }
        new
    }

    /// Whether a newer version is installed, so that a restart is offered.
    pub(super) fn installed(&self) -> bool {
        self.update.is_some()
    }

    fn update_shows(&self) -> bool {
        self.update.as_ref().is_some_and(|update| !update.dismissed)
    }

    fn hear(&mut self, notice: Notice) {
        let is_failure = |told: &Told| matches!(told, Told::NotSaved(_));
        match notice {
            Notice::Failing(error) => {
                let failure = Told::NotSaved(error);
                match self.told.iter_mut().find(|told| is_failure(told)) {
                    Some(told) => *told = failure,
                    // What is being lost now goes before what was.
                    None => self.told.insert(0, failure),
                }
            }
            Notice::Written => self.told.retain(|told| !is_failure(told)),
            Notice::SetAside { name, yesterday } => {
                self.told.push(Told::SetAside { name, yesterday });
            }
        }
    }

    /// The person answered the notice that shows.
    pub(super) fn answer<P: Platform>(app: &mut Common<P>, answer: Answer) {
        log::debug(format_args!("the person answered a notice: {answer:?}"));
        match answer {
            Answer::DismissUpdate => {
                if let Some(update) = &mut app.notices.update {
                    update.dismissed = true;
                }
                return;
            }
            // Its button runs the standard command (`session.rs`).
            Answer::Restart => return,
            Answer::TryAgain | Answer::RestoreWindows | Answer::Seen => {}
        }
        // A write that fails again brings its notice back, so the person
        // and the reader are told how the new try went.
        if !app.notices.told.is_empty() {
            app.notices.told.remove(0);
        }
        match answer {
            Answer::TryAgain => app.runtime.store().try_again(),
            Answer::RestoreWindows => app.asks.push(AppAsk::Restore),
            Answer::Seen | Answer::Restart | Answer::DismissUpdate => {}
        }
    }
}

impl<P: Platform> AppHost<P> {
    /// Shows the first of the app's notices in the window it is for.
    pub(super) fn show_notices(&mut self) {
        for notice in self.app.runtime.store().take_notices() {
            self.app.notices.hear(notice);
        }
        let shown = self.app.notices.told.first().cloned();
        let there = |id: &PublicId| self.windows.iter().any(|window| window.public == *id);
        let window = match &shown {
            None => None,
            Some(_) => self.app.notices.window.filter(there).or_else(|| {
                let index = self.used_last().unwrap_or(0);
                self.windows.get(index).map(|window| window.public)
            }),
        };
        self.app.notices.window = window;
        let updated = self.app.notices.update_shows().then(|| self.app_name());
        for index in 0..self.windows.len() {
            let public = self.windows[index].public;
            let updated = updated.clone().filter(|_| !self.is_quit_window(public));
            let host = &mut self.windows[index];
            let told = shown.as_ref().filter(|_| window == Some(host.public));
            if host.dock.notice.as_ref() != told || host.dock.updated != updated {
                host.dock.notice = told.cloned();
                host.dock.updated = updated;
                host.enter();
                host.show_dock(&mut self.app);
            }
        }
    }
}

impl WindowHost {
    /// The notices for the root stack, when the window shows any.
    pub(super) fn notice_node(&self) -> Option<Rc<Node>> {
        let bars: Vec<Element<()>> = self.update_bar().into_iter().chain(self.told_bar()).collect();
        if bars.is_empty() {
            return None;
        }
        Some(arrange(Arrangement::Col, bars).spacing(BETWEEN).padding(MARGIN).into_element().node)
    }

    /// The bar that says a newer version of the app, `dock.updated`, is
    /// installed.
    fn update_bar(&self) -> Option<Element<()>> {
        let app = self.dock.updated.as_ref()?;
        let button = |label: &'static str, answer| {
            own_button::<()>(Text::message(label), Press::Notice(answer), Emphasis::Plain)
        };
        Some(own_info_bar(
            InfoKind::Info,
            Text::message("dukui-notice-updated").arg("app", app.as_str()),
            row![
                button("dukui-notice-restart", Answer::Restart),
                button("dukui-notice-close", Answer::DismissUpdate),
            ]
            .spacing(BETWEEN)
            .into_element(),
        ))
    }

    fn told_bar(&self) -> Option<Element<()>> {
        let told = self.dock.notice.as_ref()?;
        let button = |label: &'static str, answer| {
            own_button::<()>(Text::message(label), Press::Notice(answer), Emphasis::Plain)
        };
        let bar = match told {
            Told::NotSaved(error) => own_info_bar(
                InfoKind::Error,
                Text::message("dukui-notice-not-saved").arg("reason", error.reason()),
                button("dukui-notice-try-again", Answer::TryAgain),
            ),
            Told::SetAside { name, yesterday } => own_info_bar(
                InfoKind::Warning,
                Text::message(match yesterday {
                    true => "dukui-notice-set-aside-yesterday",
                    false => "dukui-notice-set-aside",
                })
                .arg("file", name.as_str()),
                button("dukui-notice-seen", Answer::Seen),
            ),
            Told::NotRestored => own_info_bar(
                InfoKind::Warning,
                Text::message("dukui-notice-not-restored"),
                row![
                    button("dukui-notice-restore", Answer::RestoreWindows),
                    button("dukui-notice-not-now", Answer::Seen),
                ]
                .spacing(BETWEEN)
                .into_element(),
            ),
        };
        Some(bar)
    }
}
