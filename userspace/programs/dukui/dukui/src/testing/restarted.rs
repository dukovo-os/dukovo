// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test's app ended and started again, with the files the last run left
//! (section 21.3 of the design).

use super::TestApp;
use crate::App;

/// Says how a test's app ends before it starts again
/// ([`TestApp::restarted`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// The person quits the app: its windows do not come back. A window
    /// that asks about its changes closes without them.
    Quit,
    /// The person signs out, or the system restarts for an update.
    SignOut,
    /// The app is gone at once, with what it had not saved.
    Crash,
}

impl TestApp {
    /// Ends the app as `ending` says, and gives a test of `app`, the same
    /// app as `main` builds it, that starts with the files this run left:
    /// its stored models, and the windows of the components it restores.
    /// The test's clock and the look it set stay.
    ///
    /// DukUI saves an app's windows as the person signs out, and 30
    /// seconds after a command, so a test of a crash moves its clock on
    /// with [`TestApp::advance`] first.
    ///
    /// # Panics
    ///
    /// When the app cannot end.
    #[must_use]
    pub fn restarted(mut self, ending: Ending, app: App) -> TestApp {
        self.start_again(ending, app);
        self
    }

    /// Ends the app as `ending` says and has `app` start in its place at
    /// the next call that needs it running.
    pub(super) fn start_again(&mut self, ending: Ending, app: App) {
        // An app that ended by itself as it started has nothing to end.
        if self.engine.is_some() {
            self.settle_work();
        }
        if let Some(mut engine) = self.engine.take() {
            let ended = engine.host.end(ending);
            ended.unwrap_or_else(|error| panic!("the test's app could not end: {error}"));
        }
        self.waiting = Some(app);
    }
}
