// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines that a person can take out of the menus about files: which
//! menus and lines those are, for the page of Settings that lists them
//! ([`EDITED`]), and a menu without the ones that are out
//! ([`Menu::without`]).
//!
//! They are kept where the desktop keeps those of its own menus, in
//! `menus.hidden` of desktop.json(5), by [`Menu::name`] and the line's ID.
//! A line that is not listed here is never left out: Properties, so that no
//! menu is empty, "Edit this menu", the way to have a line back, and what
//! unlocks a drive.

use dukui::{Text, t};
use settings_file::desktop::Hidden;

use super::{Does, Menu, Part, plain_words, tidy};

/// A menu whose lines a person can take out.
#[derive(Debug)]
pub struct Edited {
    /// Its name in the settings, [`Menu::name`].
    pub name: &'static str,
    /// What it is the menu of: "A file".
    words: fn() -> Text,
    /// The lines, in the order of the menu, those of the row of pictures
    /// first.
    lines: &'static [Lines],
}

/// Lines that are taken out together, as one entry of the list.
#[derive(Debug)]
enum Lines {
    /// One line.
    One(Does),
    /// Two of which a menu has the one or the other. The first gives the
    /// words.
    Either(Does, Does),
    /// One that opens a menu of its own, whole, or all that apps add.
    More(&'static str),
}

use Lines::{Either, More, One};

/// The menus, in the order in which they are offered.
pub static EDITED: [Edited; 6] = [
    Edited {
        name: "file",
        words: || t!("file-kit-menu-file"),
        lines: &[
            One(Does::Cut),
            One(Does::Copy),
            One(Does::Rename),
            One(Does::Trash),
            One(Does::ExtractHere),
            One(Does::ExtractTo),
            One(Does::Open),
            One(Does::Install),
            More("open-with"),
            One(Does::Preview),
            One(Does::Wallpaper),
            More("from-apps"),
            Either(Does::ShowTarget, Does::PointElsewhere),
            One(Does::CopyPath),
            One(Does::Compress),
            Either(Does::AddFavorite, Does::RemoveFavorite),
            One(Does::EarlierVersions),
            More("more"),
        ],
    },
    Edited {
        name: "folder",
        words: || t!("file-kit-menu-folder"),
        lines: &[
            One(Does::Cut),
            One(Does::Copy),
            One(Does::Rename),
            One(Does::Share),
            One(Does::Trash),
            One(Does::Open),
            One(Does::OpenInTab),
            One(Does::OpenInWindow),
            One(Does::OpenBeside),
            One(Does::OpenInTerminal),
            One(Does::Preview),
            One(Does::ShowTarget),
            One(Does::PasteInto),
            One(Does::CopyPath),
            One(Does::Compress),
            Either(Does::AddFavorite, Does::RemoveFavorite),
            One(Does::EarlierVersions),
            More("more"),
        ],
    },
    Edited {
        name: "program",
        words: || t!("file-kit-menu-program"),
        lines: &[
            One(Does::Cut),
            One(Does::Copy),
            One(Does::Rename),
            One(Does::Trash),
            One(Does::Run),
            More("open-with"),
            One(Does::OpenInTerminal),
            One(Does::Preview),
            More("from-apps"),
            One(Does::CopyPath),
            One(Does::Compress),
            Either(Does::AddFavorite, Does::RemoveFavorite),
            One(Does::EarlierVersions),
            More("more"),
        ],
    },
    Edited {
        name: "several-files",
        words: || t!("file-kit-menu-several"),
        lines: &[
            One(Does::Cut),
            One(Does::Copy),
            One(Does::Trash),
            One(Does::Open),
            More("open-with"),
            One(Does::Preview),
            More("from-apps"),
            One(Does::ExtractHere),
            One(Does::ExtractTo),
            One(Does::Compress),
            One(Does::NewFolderWithThese),
            One(Does::Rename),
            One(Does::CopyPath),
            More("more"),
        ],
    },
    Edited {
        name: "drive",
        words: || t!("file-kit-menu-drive"),
        lines: &[
            One(Does::Open),
            One(Does::OpenInTab),
            One(Does::OpenInWindow),
            One(Does::Eject),
            One(Does::RenameDrive),
            One(Does::WhatUsesSpace),
        ],
    },
    Edited {
        name: "folder-empty-part",
        words: || t!("file-kit-menu-empty-part"),
        lines: &[
            More("view"),
            More("sort"),
            More("group"),
            More("new"),
            One(Does::Paste),
            One(Does::PasteLink),
            One(Does::Undo),
            One(Does::SelectAll),
            One(Does::OpenInTerminal),
            One(Does::EarlierVersions),
        ],
    },
];

/// Lines that a person takes out of a menu, or has back.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// The IDs of the lines, of which `menus.hidden` has all or none.
    pub ids: Vec<&'static str>,
    /// What they are called.
    pub words: Text,
    /// Their picture, by its name in the system's set.
    pub icon: Option<&'static str>,
}

impl Lines {
    fn ids(&self) -> impl Iterator<Item = &'static str> {
        let (one, other) = match self {
            One(does) => (does.id(), None),
            Either(does, or) => (does.id(), Some(or.id())),
            More(id) => (*id, None),
        };
        std::iter::once(one).chain(other)
    }

    fn choice(&self) -> Choice {
        let (words, icon) = match self {
            // What says how many it is about is asked for one.
            One(Does::Rename) => (t!("file-kit-line-rename", count = 1), Does::Rename.icon()),
            One(Does::CopyPath) => (t!("file-kit-line-copy-path", count = 1), None),
            One(Does::Undo) => (t!("file-kit-line-undo"), Does::Undo.icon()),
            One(does) | Either(does, _) => (plain_words(does), does.icon()),
            More("view") => (t!("file-kit-line-view"), Some("view-grid")),
            More("sort") => (t!("file-kit-line-sort"), Some("view-sort")),
            More("group") => (t!("file-kit-line-group"), None),
            More("new") => (t!("file-kit-line-new"), Some("list-add")),
            More("open-with") => (t!("file-kit-line-open-with"), None),
            More("from-apps") => (t!("file-kit-line-from-apps"), None),
            More(_) => (t!("file-kit-line-more"), None),
        };
        Choice { ids: self.ids().collect(), words, icon }
    }
}

impl Edited {
    /// What it is the menu of: "A file".
    #[must_use]
    pub fn words(&self) -> Text {
        (self.words)()
    }

    /// The lines that can be taken out.
    pub fn choices(&self) -> impl Iterator<Item = Choice> {
        self.lines.iter().map(Lines::choice)
    }
}

impl Menu {
    /// The same without the lines that `hidden`, which is `menus.hidden` of
    /// desktop.json(5), has for it. A rule at an end or beside another goes
    /// with the lines it stood between.
    #[must_use]
    pub fn without(mut self, hidden: &Hidden) -> Menu {
        let edited = EDITED.iter().find(|menu| menu.name == self.name);
        let (Some(edited), Some(out)) = (edited, hidden.get(self.name)) else { return self };
        let may_go = |id: &str| edited.lines.iter().flat_map(Lines::ids).any(|its| its == id);
        let shows = |id: &str| !(out.iter().any(|its| its == id) && may_go(id));
        self.row.retain(|line| shows(line.does.id()));
        self.parts.retain(|part| match part {
            Part::Line(line) => shows(line.does.id()),
            Part::Rule => true,
            Part::More { id, .. } => shows(id),
        });
        tidy(&mut self.parts);
        self
    }
}
