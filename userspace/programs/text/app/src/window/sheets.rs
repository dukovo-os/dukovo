// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The questions the window asks over itself (drawings 02 and 06).

use dukui::prelude::*;
use file_kit::names::{self, Units};

use super::{Editor, EditorCommand};
use crate::content::Holds;
use crate::sizes::{HUGE, Huge};

impl Editor {
    /// The question that is open. What DukUI asks before a save is its own.
    pub(super) fn sheet(&self) -> Option<Dialog<EditorCommand>> {
        let dialog = match self.doc.get().holds {
            Holds::TooMuch(huge) if !self.is_reading && self.unread.is_none() => {
                self.which_part(huge)
            }
            _ if self.asks_why => task_dialog(t!("text-ask-secret", name = self.doc.name()))
                .icon("dialog-information")
                .content(t!("text-ask-secret-detail")),
            _ => return None,
        };
        Some(dialog.on_cancel(EditorCommand::Dismiss))
    }

    fn which_part(&self, huge: Huge) -> Dialog<EditorCommand> {
        let size = |bytes| names::size(bytes, Units::Thousand);
        let title = t!("text-ask-part", name = self.doc.name(), size = size(huge.size));
        let why =
            if huge.size > HUGE { t!("text-ask-part-huge") } else { t!("text-ask-part-full") };
        let needs = size(huge.needs());
        let memory = match huge.free {
            Some(free) => t!("text-ask-part-memory", needs = needs, free = size(free)),
            None => t!("text-ask-part-needs", needs = needs),
        };
        task_dialog(title)
            .icon("text-x-log")
            .content(t!("text-ask-part-detail", why = why, memory = memory))
            .command_link(EditorCommand::ReadEnd)
            .command_link(EditorCommand::ReadBeginning)
            .command_link(EditorCommand::ReadAll)
    }
}
