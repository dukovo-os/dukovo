// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person can do with the files on the desktop. An icon has the menu
//! that its file has in Atlas, without what needs tabs, a sidebar or a
//! folder at the other side, and with a line that shows it there.

use dukui::t;

use super::{Around, Does, Line, Menu, Part, keep, tidy};

impl Does {
    /// Whether it can be done with a file on the desktop.
    #[must_use]
    pub fn is_for_desktop(&self) -> bool {
        matches!(
            self,
            Does::Open
                | Does::OpenWith(_)
                | Does::OpenWithOther
                | Does::Preview
                | Does::Wallpaper
                | Does::Install
                | Does::ExtractHere
                | Does::ExtractTo
                | Does::Compress
                | Does::EarlierVersions
                | Does::OpenInTerminal
                | Does::Run
                | Does::LookInside
                | Does::Uninstall
                | Does::ShowTarget
                | Does::PointElsewhere
                | Does::Cut
                | Does::Copy
                | Does::PasteInto
                | Does::CopyPath
                | Does::CopyTo
                | Does::CopyInto(_)
                | Does::MoveTo
                | Does::MoveInto(_)
                | Does::Duplicate
                | Does::MakeLink
                | Does::NewFolderWithThese
                | Does::UseAsTemplate
                | Does::Rename
                | Does::Trash
                | Does::DeleteForGood
                | Does::Properties
                | Does::EditMenu
        )
    }
}

impl Around<'_> {
    /// The menu of what is chosen on the desktop.
    #[must_use]
    pub fn on_desktop(&self) -> Menu {
        let mut menu = self.menu();
        menu.row.retain(|line| line.does.is_for_desktop());
        keep(&mut menu.parts, Does::is_for_desktop);
        let shows = Line { words: t!("file-kit-line-show"), ..self.line(Does::OpenItsFolder) };
        let after = menu.parts.iter().position(|part| *part == Part::Rule);
        let after = after.map_or(menu.parts.len(), |rule| rule + 1);
        menu.parts.insert(after, Part::Line(shows));
        tidy(&mut menu.parts);
        menu
    }
}
