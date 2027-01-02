// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test's window server that ends and comes back (section 25.4), as when it
//! crashes: the app goes on without a window, and its windows open again on
//! the next one with all they held. `reconnect_tests` holds the app to it.

use std::time::{Duration, Instant};

use super::TestApp;

/// How long an app that lost its window server lets pass between its first
/// try and the second, which finds one that is back by then.
const NEXT_TRY: Duration = Duration::from_secs(1);

impl TestApp {
    /// The window server ends, as when it crashes. No window shows until
    /// [`TestApp::start_window_server`], but the app goes on: its commands
    /// run, and its models are kept. A real one that finds no window server
    /// for a minute ends, and so does the test's.
    ///
    /// # Panics
    ///
    /// If the app ends with its window server.
    pub fn end_window_server(&mut self) {
        self.settle();
        self.engine_mut().forget_captures();
        self.engine_mut().forget_terminals();
        let host = &mut self.engine_mut().host;
        host.platform_mut().end_server();
        host.wait(Instant::now()).expect("the app goes on without a window server");
        self.settle();
    }

    /// The window server is there again: a second later, on the test's
    /// clock, the app finds it, and its windows are open and have what they
    /// held.
    pub fn start_window_server(&mut self) {
        self.engine_mut().host.platform_mut().start_server();
        self.advance(NEXT_TRY);
        self.settle();
    }
}
