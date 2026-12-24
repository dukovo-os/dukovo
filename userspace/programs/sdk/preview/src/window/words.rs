// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Words that say how something is: with a sign before them where something
//! is wrong or worth a look, so that no color alone says it.

use dukui::Weight;
use dukui::prelude::*;

use super::command::PreviewCommand;

/// How words look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// As the first thing to read.
    Strong,
    /// The same, with the sign of an error.
    Bad,
    /// As what goes with a picture, with the sign of something to look at.
    Warn,
    /// As what goes with a picture there is nothing to say of.
    Quiet,
}

/// `words` in one line.
pub fn said(words: Text, look: Look) -> Element<PreviewCommand> {
    let bold = TextStyle::body().weight(Weight::Bold);
    let (sign, words) = match look {
        Look::Strong => (None, text(words).style(bold)),
        Look::Bad => (Some("dialog-error"), text(words).style(bold)),
        Look::Warn => (Some("dialog-warning"), text(words).caption()),
        Look::Quiet => (None, text(words).caption()),
    };
    // The words say it all to the screen reader.
    row![sign.map(dukui::icon::decorative), words.single_line()]
        .spacing(Space::Tight)
        .align(Align::Center)
}
