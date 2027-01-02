// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window says of a document whose file belongs to the system or is
//! read by a program (section 21.4 of the design): that an administrator is
//! asked, what the program found wrong before a save, and what is still to
//! be done after it. How such a save goes is in `asked.rs`.

use super::asked::Told;
use super::commands::{Cmd, message};
use super::contract::Document;
use super::open::Saves;
use super::window::DocumentWindow;
use crate::bar::close_mark;
use crate::controls::strip;
use crate::element::{Act, Element, IntoElement};
use crate::{
    Component, Dialog, FileCheck, FileMistake, InfoKind, Reason, Text, button, task_dialog,
};

impl<T: Document, C: Component> DocumentWindow<T, C> {
    /// The question before a text is saved that the program cannot use, or
    /// was not asked about.
    pub(super) fn asks_of_program(&self) -> Option<Dialog<Cmd>> {
        let doc = self.doc()?;
        let open = doc.0.get();
        let (told, saves) = (open.told(), open.saves()?);
        told.asks?;
        let check = saves.system.as_ref().and_then(|system| system.check.as_ref());
        let dialog = match told.unchecked {
            Some(why) => task_dialog(message("ask-unchecked").arg("name", doc.name()))
                .content(why.reason())
                .button(Cmd::SaveAnyway),
            None => would_not_start(check, &told.mistakes),
        };
        Some(dialog.icon("dialog-warning").on_cancel(Cmd::Back).cancel_words(message("back")))
    }

    /// What is to be said of a file that others have a say in, while nothing
    /// keeps it from being saved.
    pub(super) fn of_system(saves: &Saves, told: &Told) -> Option<Element<Cmd>> {
        let press = |command: Cmd| button(command).into_element();
        let Some(saved) = &told.saved else {
            let words = || strip(InfoKind::Warning, None, message("administrator"), Vec::new());
            return saves.needs_administrator().then(words);
        };
        let system = saves.system.as_ref();
        let words = system.and_then(|system| system.after.clone());
        let has_command = system.is_some_and(|system| system.command.is_some());
        // What the person changed since would go with it.
        let takes_back = saved.by_administrator.is_some() && !saves.saving.is_edited();
        let ways = [has_command.then_some(Cmd::CopyCommand), takes_back.then_some(Cmd::Unsave)];
        let mut buttons: Vec<_> = ways.into_iter().flatten().map(press).collect();
        buttons.push(close_mark(Act::own(Cmd::DismissSaved)));
        let words = words.unwrap_or_else(|| message("saved"));
        Some(strip(InfoKind::Success, None, words, buttons))
    }
}

/// The question over a text with `mistakes`, for which the program would not
/// start.
fn would_not_start(check: Option<&FileCheck>, mistakes: &[FileMistake]) -> Dialog<Cmd> {
    let title = match check {
        Some(FileCheck::Service(name)) => message("ask-service").arg("name", Text::data(name)),
        _ => message("ask-ssh"),
    };
    let mut dialog = task_dialog(title);
    if let Some(first) = mistakes.first() {
        let words = Text::data(&first.words);
        let words = match first.line {
            Some(line) => message("says-at").arg("line", line).arg("words", words),
            None => message("says").arg("words", words),
        };
        let more = mistakes.len() - 1;
        let and_more = || message("says-more").arg("first", words.clone()).arg("more", more);
        dialog = dialog.content(if more == 0 { words } else { and_more() });
    }
    if check == Some(&FileCheck::Sshd) {
        dialog = dialog.footer(message("ask-ssh-risk"));
    }
    if mistakes.iter().any(|mistake| mistake.line.is_some()) {
        dialog = dialog.button(Cmd::GoToMistake).primary();
    }
    dialog.button(Cmd::SaveAnyway)
}
