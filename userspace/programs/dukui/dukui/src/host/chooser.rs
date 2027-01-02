// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the app host passes between the window shown and the runtime's
//! choosers (`runtime/chooser.rs`) and sign-ins (`runtime/sign_in.rs`).

use dukui_platform::Platform;

use super::{AppHost, Common, WindowHost};
#[cfg(feature = "testing")]
use crate::chain::DialogKind;
#[cfg(feature = "testing")]
use crate::cx::dialog_kind;

impl WindowHost {
    /// Asks for the window's name for other programs, if the desktop's
    /// chooser is to open over it: the name of the modal dialog that it
    /// shows, where it has one, as the chooser is asked for from there.
    pub(super) fn ask_for_chooser<P: Platform>(&self, app: &mut Common<P>) {
        if app.runtime.chooser_wanted(self.root)
            && let Err(error) = app.platform.export(self.asking().unwrap_or(self.id))
        {
            app.runtime.choose_here(self.root, &error);
        }
    }

    /// The window server named the window: `handle`.
    pub(super) fn exported<P: Platform>(&mut self, app: &mut Common<P>, handle: String) {
        let env = self.tree.env();
        app.runtime.choose_over(self.root, handle.clone(), &|text| env.text(text));
        app.runtime.sign_in_over(self.root, handle);
        // DukUI's own chooser shows if the desktop's could not be asked for.
        self.show_view(app);
    }
}

impl<P: Platform> AppHost<P> {
    /// Asks for the name for other programs of the window that a sign-in is
    /// to open over.
    pub(super) fn ask_for_sign_in(&mut self) {
        let Some(root) = self.app.runtime.sign_in_wanted(self.app.outbox.is_some()) else { return };
        let window = self.windows.iter().find(|window| window.root == root && window.open);
        let Some(window) = window else {
            return self.app.runtime.sign_in_failed(&"its window is not open");
        };
        if let Err(error) = self.app.platform.export(window.asking().unwrap_or(window.id)) {
            self.app.runtime.sign_in_failed(&error);
        }
    }
}

#[cfg(feature = "testing")]
impl<P: Platform> AppHost<P> {
    /// The kind of chooser open over the driven window.
    pub(super) fn open_chooser(&self) -> Option<DialogKind> {
        let mode = self.app.runtime.chooser_mode(self.shown().root)?;
        Some(dialog_kind(mode))
    }

    /// Answers the driven window's chooser with `files`, as a test does.
    /// Returns false when none is open.
    pub(crate) fn answer_chooser(&mut self, files: Vec<crate::file::FileRef>) -> bool {
        let (window, app) = self.split();
        let answered = app.runtime.answer_chooser(window.root, files);
        if answered {
            window.run_batch(app);
        }
        answered
    }

    /// The sheet of Print, where it is open over the driven window.
    pub(super) fn open_print(&self) -> Option<DialogKind> {
        self.app.runtime.prints(self.shown().root).then_some(DialogKind::Print)
    }

    /// The job on the driven window's sheet of Print, and what it is called:
    /// a job with no name is called as its window is.
    pub(crate) fn printed_job(&self) -> Option<(crate::print::dialog::Job, String)> {
        let window = self.shown();
        let job = self.app.runtime.printed_job(window.root)?;
        let name = window.tree.env().text(&job.with(crate::print::PrintJob::name));
        let name = if name.trim().is_empty() { window.title.clone() } else { name };
        Some((job, name))
    }

    /// Answers the driven window's sheet of Print with `outcome`, as a test
    /// does. Returns false when none is open.
    pub(crate) fn answer_print(&mut self, outcome: crate::print::PrintOutcome) -> bool {
        let (window, app) = self.split();
        let answered = app.runtime.answer_print(window.root, outcome);
        if answered {
            window.run_batch(app);
        }
        answered
    }

    /// Takes `home` for the person's home folder in the app's choosers.
    pub(crate) fn set_chooser_home(&mut self, home: std::path::PathBuf) {
        self.app.runtime.set_chooser_home(home);
    }
}
