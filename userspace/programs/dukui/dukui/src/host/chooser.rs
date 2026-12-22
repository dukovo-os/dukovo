// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the app host passes between the window shown and the runtime's
//! choosers (`runtime/chooser.rs`).

use dukui_platform::Platform;

use super::AppHost;
use crate::chain::DialogKind;
use crate::cx::dialog_kind;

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

    /// Takes `home` for the person's home folder in the app's choosers.
    pub(crate) fn set_chooser_home(&mut self, home: std::path::PathBuf) {
        self.app.runtime.set_chooser_home(home);
    }
}
