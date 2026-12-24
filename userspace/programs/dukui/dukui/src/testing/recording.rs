// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test's app and what entered it: [`TestApp::recording`] and
//! [`TestApp::replay`] (section 24.4 of the design).

use super::TestApp;
use crate::app::Begin;
use crate::recording::{Played, Recording};

impl TestApp {
    /// What entered the app since it started, by which another like it is
    /// brought to the same state ([`TestApp::replay`]).
    ///
    /// ```no_run
    /// # use dukui::testing::TestApp;
    /// # fn notes_app() -> dukui::App { unimplemented!() }
    /// let mut app = TestApp::new(notes_app());
    /// app.press("Ctrl+N");
    /// app.recording().save("tests/recordings/a-new-note.jsonl").unwrap();
    /// ```
    ///
    /// # Panics
    ///
    /// For an app that is the desktop, of which none is kept.
    pub fn recording(&mut self) -> Recording {
        self.show();
        let recording = self.engine_mut().host.runtime().recording();
        recording.expect("no recording is kept of the desktop's app")
    }

    /// Starts the app with what entered it as `recording` was made, and
    /// says how far that went. The commands that ran then run again, at the
    /// times they did, and end in the same state; no task runs until the
    /// recording has ended, and no file is read. The app's window opens
    /// after it, and the test's clock stands where the recording ends.
    ///
    /// ```no_run
    /// # use dukui::testing::TestApp;
    /// # use dukui::Recording;
    /// # fn notes_app() -> dukui::App { unimplemented!() }
    /// let mut app = TestApp::new(notes_app());
    /// let recording = Recording::read("tests/recordings/a-new-note.jsonl").unwrap();
    /// let played = app.replay(&recording);
    /// assert!(played.is_whole(), "{played}");
    /// ```
    ///
    /// # Panics
    ///
    /// When the app has started already, as it does with the first call
    /// that needs it to run, or when the recording is of another app.
    pub fn replay(&mut self, recording: &Recording) -> Played {
        self.replay_to(recording, None)
    }

    /// Plays `recording` as [`TestApp::replay`] does, up to the `until`th
    /// command.
    pub(crate) fn replay_to(&mut self, recording: &Recording, until: Option<usize>) -> Played {
        let Some(app) = &mut self.waiting else {
            panic!("the app runs already, and a recording is played as it starts");
        };
        assert_eq!(recording.app(), app.id, "the recording is of another app");
        app.begin = Begin::Played(recording.clone(), until);
        self.clock.set(recording.last_at());
        self.start();
        self.engine_mut().played.take().expect("the app that starts plays the recording")
    }
}
