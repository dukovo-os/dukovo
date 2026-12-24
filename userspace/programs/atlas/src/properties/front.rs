// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window asks before it goes on: who is to be added to a list, and
//! the questions before an eject or before the Trash is emptied, in the words
//! that the window of Atlas has for them.

use dukui::prelude::*;
use file_kit::names;
use file_kit::work::words;
use file_work::ask::Row;
use file_work::drives::{Refused, User};
use file_work::plan::Whom;

use super::{Properties, PropertiesCommand, Subject};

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
    /// Work goes on, on the drive that is to be ejected.
    Works(Box<Row>),
    /// The Trash of the drive that is to be ejected holds something.
    Trash,
    /// These programs have something open on it.
    InUse(Vec<User>),
    /// Whether the Trash of the drive is to be emptied.
    Empty,
}

impl Properties {
    /// The dialog in front of the window, if one is.
    pub(super) fn dialog(&self) -> Option<Dialog<PropertiesCommand>> {
        Some(match self.front.as_ref()? {
            Front::Add { picked, to_add } => self.add_dialog(*picked, to_add),
            Front::Works(row) => self.works_dialog(row),
            Front::Trash => self.trash_dialog(),
            Front::InUse(users) => self.in_use_dialog(users),
            Front::Empty => self.empty_dialog(),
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

    /// The icon and the words of the drive.
    fn drive_shown(&self) -> (&'static str, Text) {
        let common = self.common.get();
        let drive = match &self.subject {
            Subject::Drive(device) => common.drive(device),
            Subject::Files(_) => None,
        };
        drive.map_or_else(
            || ("drive-removable-media-usb", self.name()),
            |drive| (drive.icon(), drive.words()),
        )
    }

    /// Whether to eject while work on the drive goes on.
    fn works_dialog(&self, row: &Row) -> Dialog<PropertiesCommand> {
        let common = self.common.get();
        let large = t!("atlas-drive-works", what = words::doing(row, common.places()));
        let below = t!("atlas-drive-works-ask", left = words::state(row, common.places()));
        task_dialog(large)
            .icon(self.drive_shown().0)
            .content(below)
            .button(PropertiesCommand::EjectWhenDone)
            .button(PropertiesCommand::StopAndEject)
            .on_cancel(PropertiesCommand::Cancel)
    }

    /// Whether to eject with files in the Trash of the drive.
    fn trash_dialog(&self) -> Dialog<PropertiesCommand> {
        let bytes = self.read.as_ref().map_or(0, |read| read.trash);
        let size = names::size(bytes, self.common.get().units());
        let large = t!("atlas-drive-trash", drive = self.drive_shown().1, size = size);
        task_dialog(large)
            .icon("user-trash")
            .content(t!("atlas-drive-trash-ask"))
            .button(PropertiesCommand::EjectNow)
            .button(PropertiesCommand::EmptyAndEject)
            .on_cancel(PropertiesCommand::Cancel)
    }

    /// What keeps the drive from being ejected.
    fn in_use_dialog(&self, users: &[User]) -> Dialog<PropertiesCommand> {
        let (icon, drive) = self.drive_shown();
        let large = file_kit::drives::refused(&Refused::InUse(users.to_vec()), drive);
        let dialog = task_dialog(large).icon(icon).content(t!("atlas-drive-in-use-ask"));
        let window = users.iter().find(|user| user.window);
        let dialog = match window {
            Some(user) => dialog.button(PropertiesCommand::ShowProgram {
                process: u64::from(user.process),
                program: names::shown(&user.name).into_owned(),
            }),
            None => dialog,
        };
        dialog.button(PropertiesCommand::EjectNow).on_cancel(PropertiesCommand::Cancel)
    }

    /// Whether to empty the Trash of the drive.
    fn empty_dialog(&self) -> Dialog<PropertiesCommand> {
        let large = t!("atlas-ask-empty-drive", drive = self.drive_shown().1);
        task_dialog(large)
            .icon("user-trash")
            .content(t!("atlas-ask-no-undo"))
            .button(PropertiesCommand::EmptyNow)
            .on_cancel(PropertiesCommand::Cancel)
    }
}
