// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Carries a window's requests to confirm the person to the window server.

use dukui_platform::Platform;

use super::{Common, WindowHost};
use crate::Text;
use crate::verify::{Verified, one_line};

impl WindowHost {
    /// Sends the `cx.verify_person` requests of this window.
    pub(super) fn send_verify_asks<P: Platform>(&mut self, app: &mut Common<P>) {
        for ask in app.runtime.take_verify_asks(self.root) {
            let reason = one_line(&self.tree.env().text(ask.reason()));
            let number = app.runtime.verify_number();
            let sent = app.platform.verify_person(self.id, number, &reason, ask.within_ms());
            match sent {
                Ok(()) => app.runtime.verify_sent(number, ask),
                Err(_) => {
                    let why = Text::message("dukui-verify-unavailable");
                    app.runtime.answer_verify(ask, Verified::Unavailable(why));
                }
            }
        }
    }
}
