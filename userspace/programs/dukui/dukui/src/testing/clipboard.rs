// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clipboard of a test app (section 23.2 of the design): the person's
//! paste, what the app copied, and what another app puts there.
//!
//! The platform with no screen keeps the clipboard in memory, so a test
//! reads what `cx.copy` put on it and fills it as another program would.

use super::TestApp;
use crate::clipboard::ClipboardData;

impl TestApp {
    /// Presses Ctrl+V and lets it go, as the person pastes: the window
    /// gives it to the command that handles the standard Paste, if the
    /// window shows one, and the app settles, so the data the paste reads
    /// has arrived.
    pub fn paste(&mut self) {
        self.press("Ctrl+V");
        self.settle_work();
    }

    /// What is on the clipboard now, after the app has settled, in the
    /// kinds it was offered as; `None` when it is empty. A copy's expiry
    /// is not part of it: a test reads it from the clipboard being empty
    /// after the clock moved on.
    pub fn clipboard(&mut self) -> Option<ClipboardData> {
        self.settle_work();
        let offer = self.engine().host.platform().memory_clipboard().contents()?;
        Some(ClipboardData::from_offer(&offer))
    }

    /// Puts `data` on the clipboard as another app's copy, which the app
    /// is told of and settles.
    pub fn set_clipboard(&mut self, data: &ClipboardData) {
        self.start();
        self.engine().host.platform().memory_clipboard().put(data.offer());
        self.settle_work();
    }
}

#[cfg(test)]
mod tests;
