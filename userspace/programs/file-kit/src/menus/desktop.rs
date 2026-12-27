// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person can do with the files on the desktop. An icon has the menu
//! that its file has in Atlas, without what needs tabs, a sidebar or a
//! folder at the other side, and with a line that shows it there. A file that
//! the Super menu found has less: its folder is not in sight, so nothing is
//! made in there.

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
                | Does::Share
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

    /// Whether it can be done with a file that the Super menu found.
    #[must_use]
    pub fn is_for_super_menu(&self) -> bool {
        let makes_beside = matches!(
            self,
            Does::ExtractHere
                | Does::PasteInto
                | Does::CopyInto(_)
                | Does::MoveInto(_)
                | Does::Duplicate
                | Does::MakeLink
                | Does::NewFolderWithThese
                | Does::UseAsTemplate
        );
        let is_a_places = matches!(self, Does::OpenItsFolder | Does::AddFavorite);
        is_a_places || self.is_for_desktop() && !makes_beside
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

    /// The menu of a file that the Super menu found, which begins with where
    /// the file is.
    #[must_use]
    pub fn in_super_menu(&self) -> Menu {
        let mut menu = self.menu();
        menu.row.retain(|line| line.does.is_for_super_menu());
        let shows =
            |part: &Part| matches!(part, Part::Line(line) if line.does == Does::OpenItsFolder);
        menu.parts.retain(|part| !shows(part));
        keep(&mut menu.parts, Does::is_for_super_menu);
        menu.parts.insert(0, Part::Line(self.line(Does::OpenItsFolder)));
        menu
    }
}
