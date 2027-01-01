// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Carries a window's requests to capture the screen to the window server.

use dukui_platform::Platform;

use super::{Common, WindowHost};
use crate::capture::CaptureError;
use crate::log;

impl WindowHost {
    /// Sends the `cx.capture` requests of this window.
    pub(super) fn send_capture_asks<P: Platform>(&mut self, app: &mut Common<P>) {
        for ask in app.runtime.take_capture_asks(self.root) {
            let number = app.runtime.capture_number();
            match app.platform.capture(number, &ask.wants) {
                Ok(link) => app.runtime.capture_sent(number, self.root, ask, link),
                Err(error) => {
                    log::info(format_args!("nobody can be asked what to capture: {error}"));
                    app.runtime.refuse_capture(ask, CaptureError::NotNow);
                }
            }
        }
    }
}
