// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a test reads of the bar at the window's foot (section 23.2 of the
//! design): `app.note()` gives the note or the undo offer that shows, if
//! one does, with the words as a person reads them.

use super::TestApp;
use super::found::as_read;

/// Holds the bar at a window's foot, as `cx.offer_undo` or `cx.show_note` made
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownNote {
    /// The message.
    pub text: String,
    /// Whether it offers Undo.
    pub undo: bool,
    /// The label of its one button, Undo's or the note's command's.
    pub button: Option<String>,
}

impl TestApp {
    /// The note or undo offer at the window's foot, if one shows.
    pub fn note(&mut self) -> Option<ShownNote> {
        self.show();
        let (text, undo, button) = self.engine().host.shown().shown_bar()?;
        Some(ShownNote { text: as_read(&text), undo, button: button.map(|label| as_read(&label)) })
    }
}
