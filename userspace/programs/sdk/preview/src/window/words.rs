// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Words that say how something is: with a sign before them where something
//! is wrong or worth a look, so that no color alone says it.

use dukui::Weight;
use std::path::Path;

use dukui::prelude::*;

use super::Window;
use super::command::PreviewCommand;
use super::editor::Spot;
use crate::session::screen::Starts;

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

impl<S: Starts + 'static> Window<S> {
    /// A link to `line` of `file`, which the compiler named so, that opens
    /// it in the person's editor.
    pub(super) fn code_link(&self, file: &Path, line: u32) -> Element<PreviewCommand> {
        let spot = Spot::new(&self.whole_path(file), line, 1);
        let file = file.display().to_string();
        let words = t!("editor-spot", file = file, line = line);
        link(PreviewCommand::ShowCode(spot)).words(words).into_element()
    }
}
