// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window asks before it goes on: who is to be added to a list, and
//! the questions about a drive that a window of Atlas asks too.

use dukui::prelude::*;
use file_work::plan::Whom;

use super::rights::PropertiesWhom;
use super::{Properties, PropertiesCommand};
use crate::questions::Question;

/// What stands in front of the window.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Front {
    /// Which person or group is to be added.
    Add {
        /// Who of `to_add` is picked.
        picked: PropertiesWhom,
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
    fn add_dialog(&self, picked: PropertiesWhom, to_add: &[Whom]) -> Dialog<PropertiesCommand> {
        let offered =
            to_add.iter().map(|&whom| (PropertiesWhom::from(whom), self.whom_words(whom)));
        let offered: Vec<_> = offered.collect();
        let heading = t!("atlas-properties-add-who");
        let field = choice(picked, PropertiesCommand::Pick)
            .of(offered.iter().map(|(whom, _)| *whom).collect::<Vec<_>>())
            .label(move |whom| {
                let found = offered.iter().find(|(offered, _)| offered == whom);
                found.map_or_else(crate::words::none, |(_, words)| words.clone())
            })
            .combo()
            .into_element()
            .accessible_name(heading.clone())
            .width(Length::Fill);
        let body = col![text(heading).heading(), field].spacing(Space::Related);
        dialog(body).button(PropertiesCommand::Add).on_cancel(PropertiesCommand::Cancel)
    }
}
