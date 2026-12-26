// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The session's end, the app's last writes and updates in a test
//! (sections 7.6, 18.1 and 18.2 of the design): the test signs out or
//! installs a version as the window server tells an app of it.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use dukui_platform::Event;

use super::TestApp;
use crate::runtime::writes::Waited;

/// How long `settle` waits for the tasks an app whose windows are gone
/// still writes with: one that hangs is the test's to release. DukUI's own
/// files are the machine's to write, and have as long as `settle` waits.
const LEAVING_WAIT: Duration = Duration::from_millis(200);

/// The next sign-out's serial.
static SERIAL: AtomicU32 = AtomicU32::new(1);

/// Holds what the app told the session of a sign-out
/// ([`TestApp::sign_out`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignOut {
    /// The titles of the windows it said hold the sign-out back, in the
    /// order it named them.
    pub unsaved: Vec<String>,
    /// Whether it said that it is done, which it says once its writes
    /// are.
    pub done: bool,
    serial: u32,
}

impl TestApp {
    /// Signs the person out: the app saves its windows and closes what it
    /// can, and says which of its windows hold the sign-out and that it is
    /// done. A test reads it again, once a write the app waits for has
    /// ended, with [`TestApp::signed_out`].
    pub fn sign_out(&mut self) -> SignOut {
        self.signing_out(false)
    }

    /// Signs the person out with nothing that can hold it, as an
    /// administrator does: the app saves and writes, and closes nothing.
    pub fn sign_out_forced(&mut self) -> SignOut {
        self.signing_out(true)
    }

    fn signing_out(&mut self, forced: bool) -> SignOut {
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        self.tell(Event::SigningOut { serial, forced });
        let before = SignOut { unsaved: Vec::new(), done: false, serial };
        self.signed_out(&before)
    }

    /// What the app has told of the sign-out `of` by now.
    pub fn signed_out(&mut self, of: &SignOut) -> SignOut {
        self.settle_work();
        let platform = self.engine().host.platform();
        let title = |window| platform.title(window).unwrap_or_default().to_owned();
        let unsaved = platform
            .unsaved_told()
            .iter()
            .filter(|(serial, _)| *serial == of.serial)
            .map(|(_, window)| title(*window))
            .collect();
        let done = platform.signed_out_told().contains(&of.serial);
        SignOut { unsaved, done, serial: of.serial }
    }

    /// Has the person cancel the sign-out `of`.
    pub fn cancel_sign_out(&mut self, of: &SignOut) {
        self.tell(Event::SignOutCanceled { serial: of.serial });
    }

    /// Installs `version` of the app while it runs, as the package manager
    /// would.
    pub fn set_installed_version(&mut self, version: &str) {
        self.tell(Event::Updated { version: version.to_owned() });
    }

    /// Has the person go to another program, and come back to the window
    /// that is in front, as [`SystemEvent::Returned`] tells the app.
    ///
    /// [`SystemEvent::Returned`]: crate::system::SystemEvent::Returned
    pub fn go_and_come_back(&mut self) {
        self.start();
        let window = self.engine().window();
        self.tell(Event::Focus { window, focused: true });
        self.tell(Event::Focus { window, focused: false });
        self.tell(Event::Focus { window, focused: true });
    }

    /// Whether the app ended to start again, as it does for an update once
    /// every window closed. A test app is not started again:
    /// [`TestApp::restarted`] does that.
    pub fn restarts(&mut self) -> bool {
        self.start();
        let host = &self.engine().host;
        !host.is_leaving() && host.starts_again()
    }

    /// Waits until an app whose windows are gone has written what it
    /// waits for.
    ///
    /// # Panics
    ///
    /// When a write is still not done after as long as `settle` waits.
    pub fn finish_writes(&mut self) {
        let deadline = Instant::now() + self.settle_most;
        while self.engine().host.is_leaving() {
            assert!(Instant::now() < deadline, "the app's last writes did not end");
            self.settle_work();
        }
    }

    /// Waits for the writes of an app whose windows are gone: a little for
    /// its tasks, and until they end for its stored files.
    pub(super) fn let_writes_end(&mut self) {
        let began = Instant::now();
        while self.engine().host.is_leaving() {
            let of_task = |write| matches!(write, Waited::Task { .. });
            let tasks = self.engine_mut().host.runtime_mut().writes().any(of_task);
            let most = if tasks { LEAVING_WAIT } else { self.settle_most };
            if began.elapsed() >= most {
                return;
            }
            let wake = Instant::now() + Duration::from_millis(5);
            if let Err(error) = self.engine_mut().host.wait(wake) {
                panic!("the test's loop could not wait for the app's writes: {error}");
            }
            self.show();
        }
    }

    fn tell(&mut self, event: Event) {
        self.start();
        self.engine_mut().host.platform_mut().push(event);
        self.settle_work();
    }
}
