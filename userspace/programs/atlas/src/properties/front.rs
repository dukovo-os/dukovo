// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window asks before it goes on: who is to be added to a list, and
//! the questions about a drive that a window of Atlas asks too.

use dukui::prelude::*;
use file_work::plan::Whom;

use super::{Properties, PropertiesCommand};
use crate::questions::Question;

/// What stands in front of the window.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Front {
    /// Which person or group is to be added.
    Add {
        /// Which of `to_add` is picked.
        picked: u64,
        /// Who can be added.
        to_add: Vec<Whom>,
    },
    /// A question about the drive.
    Asks(Question),
}

impl Properties {
    /// The dialog in front of the window, if one is.
    pub(super) fn dialog(&self) -> Option<Dialog<PropertiesCommand>> {
        Some(match self.front.as_ref()? {
            Front::Add { picked, to_add } => self.add_dialog(*picked, to_add),
            Front::Asks(question) => question.dialog(&self.common.get(), PropertiesCommand::Reply),
        })
    }

    /// Who is to be added to the list.
    fn add_dialog(&self, picked: u64, to_add: &[Whom]) -> Dialog<PropertiesCommand> {
        let words: Vec<Text> = to_add.iter().map(|&whom| self.whom_words(whom)).collect();
        let heading = t!("atlas-properties-add-who");
        let field = choice(picked, PropertiesCommand::Pick)
            .of(0..words.len() as u64)
            .label(move |&at| {
                let at = usize::try_from(at).ok();
                at.and_then(|at| words.get(at).cloned()).unwrap_or_else(crate::words::none)
            })
            .combo()
            .into_element()
            .accessible_name(heading.clone())
            .width(Length::Fill);
        let body = col![text(heading).heading(), field].spacing(Space::Related);
        dialog(body).button(PropertiesCommand::Add).on_cancel(PropertiesCommand::Cancel)
    }
}
