// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Answering the emoji and symbols picker (section 14.6 of the design):
//! [`TestApp::answer_emoji_picker`] picks what a person would.

use super::TestApp;

impl TestApp {
    /// Picks `text` in the open emoji and symbols picker, as the person's
    /// Enter on it would: it is committed to the control that had the focus
    /// when the picker opened, or is the answer of the `cx.pick_emoji` that
    /// opened it. Escape closes the picker without a pick.
    ///
    /// # Panics
    ///
    /// When the picker is not open.
    pub fn answer_emoji_picker(&mut self, text: &str) {
        self.start();
        assert!(
            self.engine_mut().host.answer_emoji(Some(text.to_owned())),
            "the emoji picker is not open, so {text} is not picked: `cx.pick_emoji` or the \
             EmojiAndSymbols key opens it"
        );
        self.show();
    }
}
