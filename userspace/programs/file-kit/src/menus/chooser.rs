// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person can do in the chooser of a program (ADR 1226): find what
//! they want, and put it in order on the way. Whatever needs a second tab or
//! window, starts something or changes how Atlas is set up is left to Atlas.

use super::{Does, Menu, Part, tidy};

impl Does {
    /// Whether it can be done in a chooser.
    #[must_use]
    pub fn is_for_chooser(&self) -> bool {
        match self {
            Does::Back
            | Does::Forward
            | Does::Up
            | Does::Home
            | Does::EditPath
            | Does::Go(_)
            | Does::Open
            | Does::ShowTarget
            | Does::Cut
            | Does::Copy
            | Does::Paste
            | Does::PasteInto
            | Does::CopyPath
            | Does::Duplicate
            | Does::NewFolder
            | Does::NewFolderWithThese
            | Does::Rename
            | Does::Trash
            | Does::DeleteForGood
            | Does::Undo
            | Does::Redo
            | Does::SelectAll
            | Does::SelectOthers
            | Does::SelectByName
            | Does::Look(_)
            | Does::Sort(_)
            | Does::Down(_)
            | Does::Group(_)
            | Does::ShowColumn(_)
            | Does::FitColumn
            | Does::FitColumns
            | Does::ColumnsBack
            | Does::Larger
            | Does::Smaller
            | Does::UsualSize
            | Does::ShowHidden
            | Does::ReadAgain
            | Does::ShowMenu
            | Does::AddFavorite
            | Does::RemoveFavorite
            | Does::Eject
            | Does::Unlock
            | Does::Properties
            | Does::FolderProperties => true,
            _ => false,
        }
    }
}

impl Menu {
    /// The same with only the lines that a chooser has.
    #[must_use]
    pub fn for_chooser(mut self) -> Menu {
        self.row.retain(|line| line.does.is_for_chooser());
        keep(&mut self.parts);
        self
    }
}

/// Keeps what a chooser has of `parts`. A menu goes with its last line.
fn keep(parts: &mut Vec<Part>) {
    parts.retain_mut(|part| match part {
        Part::Line(line) => line.does.is_for_chooser(),
        Part::Rule => true,
        Part::More { parts, .. } => {
            keep(parts);
            !parts.is_empty()
        }
    });
    tidy(parts);
}
