// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menus, one function for each. Which lines a menu has, and in which
//! order, is read off here; what a line says and whether it can be used is
//! [`Around::line`]'s.

use dukui::{Text, t};
use file_work::phones::Kind;
use settings_file::files::Look;

use super::{Around, Does, Line, Menu, Part, Template};
use crate::drives::Drive;
use crate::list::There;
use crate::order::{Column, Groups};
use crate::places::Where;

/// The columns that a folder can be sorted by, in the order of the menus.
const COLUMNS: [Column; 8] = [
    Column::Name,
    Column::Changed,
    Column::Kind,
    Column::Size,
    Column::Made,
    Column::Owner,
    Column::Rights,
    Column::Ending,
];
/// Those of the Trash.
const TRASH_COLUMNS: [Column; 6] =
    [Column::Name, Column::Deleted, Column::From, Column::Size, Column::Goes, Column::Kind];

/// The groups, in the order of the menu.
const GROUPS: [Groups; 5] = [Groups::No, Groups::Name, Groups::Kind, Groups::Day, Groups::Size];

impl Around<'_> {
    fn parts(&self, does: impl IntoIterator<Item = Does>) -> Vec<Part> {
        does.into_iter().map(|does| self.part(does)).collect()
    }

    /// The lines of something that was pressed beside the rows, in the
    /// sidebar or the address: what is chosen among the rows has no say in
    /// them.
    fn of_pressed(&self, does: impl IntoIterator<Item = Does>) -> Vec<Part> {
        let lines = does.into_iter().map(|does| Line { refusal: None, ..self.line(does) });
        lines.map(Part::Line).collect()
    }

    /// The menu of what is chosen, or of the empty part when nothing is.
    #[must_use]
    pub fn menu(&self) -> Menu {
        match (self.at, self.chosen) {
            (Where::Trash, [_, ..]) => self.in_trash(),
            (Where::Computer, _) if self.drive.is_some() => self.drive(),
            (Where::Computer, _) if self.phone.is_some() => self.phone(),
            (Where::Computer, _) => self.computer(),
            (_, []) => self.empty_part(),
            (_, [_]) => self.one(),
            _ => self.several(),
        }
    }

    /// The row of pictures of a file's menu.
    fn row(&self) -> Vec<Line> {
        [Does::Cut, Does::Copy, Does::Rename, Does::Trash].map(|does| self.line(does)).into()
    }

    /// The menu of the one file, folder, link, app or program chosen.
    fn one(&self) -> Menu {
        let [item] = self.chosen else { return self.several() };
        if self.is_app() {
            let first = self.parts([Does::Open, Does::LookInside]);
            let last = self.parts([Does::Uninstall, Does::Properties]);
            return Menu {
                name: "app-folder",
                row: Vec::new(),
                parts: [first, vec![Part::Rule], last].concat(),
            };
        }
        let mut parts = Vec::new();
        let name = if item.is_folder() {
            parts.extend(self.opens_folder());
            parts.extend(self.parts([Does::OpenBeside, Does::OpenInTerminal]));
            "folder"
        } else if item.runs() {
            parts.extend(self.parts([Does::Run, Does::OpenInTerminal]));
            "program"
        } else {
            parts.push(self.part(Does::Open));
            "file"
        };
        match item.there() {
            Some(There::Nothing) => parts.push(self.part(Does::PointElsewhere)),
            Some(_) => parts.push(self.part(Does::ShowTarget)),
            None => {}
        }
        parts.push(Part::Rule);
        if item.is_folder() {
            parts.push(self.part(Does::PasteInto));
        }
        parts.push(self.part(Does::CopyPath));
        if self.is_favorite() {
            parts.push(self.part(Does::RemoveFavorite));
        } else if self.has_room_for_favorite() {
            parts.push(self.part(Does::AddFavorite));
        }
        parts.push(self.more(!item.is_folder()));
        parts.extend(self.end(Does::Properties));
        Menu { name, row: self.row(), parts }
    }

    /// The menu of several files.
    fn several(&self) -> Menu {
        let mut parts = self.parts([Does::Open]);
        parts.push(Part::Rule);
        parts.extend(self.parts([Does::NewFolderWithThese, Does::Rename, Does::CopyPath]));
        parts.push(self.more(false));
        parts.extend(self.end(Does::Properties));
        Menu { name: "several-files", row: self.row(), parts }
    }

    /// "More", with "Use as a template" for a file.
    fn more(&self, is_file: bool) -> Part {
        let mut parts = vec![
            self.sent("copy-to", t!("file-kit-line-copy-to"), Does::CopyInto, Does::CopyTo),
            self.sent("move-to", t!("file-kit-line-move-to"), Does::MoveInto, Does::MoveTo),
        ];
        parts.extend(self.parts([Does::Duplicate, Does::MakeLink]));
        if is_file {
            parts.push(self.part(Does::UseAsTemplate));
        }
        parts.push(self.part(Does::DeleteForGood));
        Part::More { id: "more", words: t!("file-kit-line-more"), icon: None, parts }
    }

    /// Copy to or Move to: the goals, and a window that asks for another.
    fn sent(
        &self,
        id: &'static str,
        words: Text,
        into: impl Fn(String) -> Does,
        choose: Does,
    ) -> Part {
        let icon = choose.icon();
        let mut parts = self.parts(self.goals.iter().map(|goal| into(goal.path.clone())));
        if !parts.is_empty() {
            parts.push(Part::Rule);
        }
        parts.push(self.part(choose));
        Part::More { id, words, icon, parts }
    }

    /// What every menu of files ends with.
    fn end(&self, properties: Does) -> [Part; 3] {
        [Part::Rule, self.part(properties), self.part(Does::EditMenu)]
    }

    /// The menu of a folder's empty part.
    #[must_use]
    pub fn empty_part(&self) -> Menu {
        let mut parts = vec![self.looks(), self.sorts(), self.groups(), Part::Rule];
        if *self.at == Where::Trash {
            parts.extend(self.parts([Does::Undo, Does::SelectAll]));
            parts.push(Part::Rule);
            parts.push(self.part(Does::EmptyTrash));
            return Menu { name: "trash-empty-part", row: Vec::new(), parts };
        }
        parts.push(self.news());
        parts.extend(self.parts([Does::Paste, Does::PasteLink, Does::Undo]));
        parts.push(Part::Rule);
        parts.extend(self.parts([Does::SelectAll, Does::OpenInTerminal]));
        parts.extend(self.end(Does::FolderProperties));
        Menu { name: "folder-empty-part", row: Vec::new(), parts }
    }

    /// The menu of what is chosen in the Trash.
    fn in_trash(&self) -> Menu {
        let mut parts = self.parts([Does::PutBack, Does::PutBackTo]);
        parts.push(Part::Rule);
        parts.push(self.part(Does::DeleteForGood));
        parts.push(Part::Rule);
        parts.push(self.part(Does::Properties));
        Menu { name: "trashed", row: Vec::new(), parts }
    }

    /// "View", with every view.
    fn looks(&self) -> Part {
        let parts = self.parts(Look::WORDS.map(|(_, look)| Does::Look(look)));
        let words = t!("file-kit-line-view");
        Part::More { id: "view", words, icon: Some("view-grid"), parts }
    }

    /// "Sort", with the columns and the two ways around.
    #[must_use]
    pub fn sorts(&self) -> Part {
        let columns = if *self.at == Where::Trash { &TRASH_COLUMNS[..] } else { &COLUMNS };
        let mut parts = self.parts(columns.iter().map(|&column| Does::Sort(column)));
        parts.push(Part::Rule);
        parts.extend(self.parts([Does::Down(false), Does::Down(true)]));
        let words = t!("file-kit-line-sort");
        Part::More { id: "sort", words, icon: Some("view-sort"), parts }
    }

    /// "Group", with what groups can be made by.
    fn groups(&self) -> Part {
        let parts = self.parts(GROUPS.map(Does::Group));
        Part::More { id: "group", words: t!("file-kit-line-group"), icon: None, parts }
    }

    /// "New", with a folder, the system's templates and the person's own.
    fn news(&self) -> Part {
        let (systems, own): (Vec<_>, Vec<_>) =
            self.templates.iter().partition(|template| template.is_systems());
        let made = |from: Vec<&Template>| {
            self.parts(from.into_iter().map(|template| Does::NewFrom(template.path.clone())))
        };
        let mut parts = self.parts([Does::NewFolder]);
        parts.extend(made(systems));
        parts.push(Part::Rule);
        if !own.is_empty() {
            parts.extend(made(own));
            parts.push(Part::Rule);
        }
        parts.push(self.part(Does::OpenTemplates));
        Part::More { id: "new", words: t!("file-kit-line-new"), icon: Some("list-add"), parts }
    }

    /// The menu of Computer's empty part.
    fn computer(&self) -> Menu {
        let mut parts = self.parts([Does::ReadAgain]);
        parts.push(Part::Rule);
        parts.push(self.part(Does::Settings));
        Menu { name: "computer-empty-part", row: Vec::new(), parts }
    }

    /// The menu of the drive that is chosen, in Computer and in the sidebar.
    #[must_use]
    pub fn drive(&self) -> Menu {
        let mut parts = self.opens_drive();
        parts.extend(self.lets_drive_go());
        if self.drive.is_some_and(|drive| drive.path().is_some()) {
            if self.drive.is_some_and(Drive::can_be_renamed) {
                parts.push(self.part(Does::RenameDrive));
            }
            parts.push(self.part(Does::WhatUsesSpace));
        }
        parts.push(Part::Rule);
        parts.push(self.part(Does::Properties));
        Menu { name: "drive", row: Vec::new(), parts }
    }

    /// How the drive is opened: at once, or with its password. One that
    /// nothing here reads is not.
    fn opens_drive(&self) -> Vec<Part> {
        let Some(drive) = self.drive else { return Vec::new() };
        if drive.is_locked() {
            return self.parts([Does::Unlock]);
        }
        if drive.path().is_none() {
            return Vec::new();
        }
        self.of_pressed([Does::Open, Does::OpenInTab, Does::OpenInWindow])
    }

    /// Eject, for a drive that a person carries.
    fn lets_drive_go(&self) -> Option<Part> {
        self.drive.filter(|drive| drive.can_be_ejected()).map(|_| self.part(Does::Eject))
    }

    /// The menu of the phone or the camera that is chosen, in Computer and
    /// in the sidebar.
    #[must_use]
    pub fn phone(&self) -> Menu {
        let mut parts = self.of_pressed([Does::Open, Does::OpenInTab, Does::OpenInWindow]);
        parts.push(Part::Rule);
        parts.extend(self.brings_in());
        parts.push(self.part(Does::Disconnect));
        Menu { name: "phone", row: Vec::new(), parts }
    }

    /// Whether there is a phone whose photos can be brought in. What plays
    /// music has none.
    #[must_use]
    pub fn brings_photos(&self) -> bool {
        self.phone.is_some_and(|phone| phone.kind != Kind::Player)
    }

    fn brings_in(&self) -> Option<Part> {
        self.brings_photos().then(|| self.part(Does::BringIn))
    }

    /// The menu of a tab.
    #[must_use]
    pub fn tab(&self) -> Menu {
        let beside = if self.two_sides { Does::SidesToTabs } else { Does::TabBeside };
        let mut parts =
            self.parts([Does::NewTab, Does::PinTab, Does::DuplicateTab, Does::TabToWindow, beside]);
        parts.push(Part::Rule);
        parts.extend(self.parts([Does::CloseTab, Does::CloseOthers, Does::Reopen]));
        Menu { name: "tab", row: Vec::new(), parts }
    }

    /// The menu of the header of a column. The name always shows.
    #[must_use]
    pub fn header(&self) -> Menu {
        let columns = if *self.at == Where::Trash { &TRASH_COLUMNS[..] } else { &COLUMNS };
        let mut parts = self.parts(columns[1..].iter().map(|&column| Does::ShowColumn(column)));
        parts.push(Part::Rule);
        parts.extend(self.parts([Does::FitColumn, Does::FitColumns, Does::ColumnsBack]));
        Menu { name: "column", row: Vec::new(), parts }
    }

    /// The menu of a step of the address.
    #[must_use]
    pub fn step(&self) -> Menu {
        let does = [Does::OpenInTab, Does::OpenInWindow, Does::CopyPath, Does::EditPath];
        Menu { name: "address-step", row: Vec::new(), parts: self.of_pressed(does) }
    }

    /// The menu of a favorite in the sidebar.
    #[must_use]
    pub fn favorite(&self) -> Menu {
        let mut parts = self.of_pressed([Does::Open, Does::OpenInTab, Does::OpenInWindow]);
        parts.push(Part::Rule);
        parts.extend(self.parts([Does::RenameHere, Does::RemoveFavorite]));
        Menu { name: "favorite", row: Vec::new(), parts }
    }

    /// The menu of a folder of the home in the sidebar.
    #[must_use]
    pub fn sidebar_folder(&self) -> Menu {
        let mut parts = self.of_pressed([Does::Open, Does::OpenInTab, Does::OpenInWindow]);
        parts.push(Part::Rule);
        parts.extend(self.parts([Does::HideFromSidebar, Does::Properties]));
        Menu { name: "sidebar-folder", row: Vec::new(), parts }
    }

    /// The menu of the Trash in the sidebar, for an [`Around`] that is at
    /// the Trash, with as many rows as it holds.
    #[must_use]
    pub fn sidebar_trash(&self) -> Menu {
        let mut parts = self.of_pressed([Does::Open, Does::OpenInTab, Does::OpenInWindow]);
        parts.push(Part::Rule);
        parts.push(self.part(Does::EmptyTrash));
        Menu { name: "sidebar-trash", row: Vec::new(), parts }
    }

    /// What a press on Atlas in the taskbar with the other button lists: the
    /// folders that are pinned, those used last, and what a new window need
    /// not be open for.
    #[must_use]
    pub fn quick_list(&self, pinned: &[String], recent: &[String]) -> Menu {
        let folders = |id, words, paths: &[String]| {
            let parts = self.parts(paths.iter().cloned().map(Does::Go));
            (!parts.is_empty()).then_some(Part::More { id, words, icon: None, parts })
        };
        let mut parts = Vec::new();
        parts.extend(folders("pinned", t!("file-kit-line-pinned"), pinned));
        parts.extend(folders("recent", t!("file-kit-line-recent"), recent));
        parts.extend(self.parts([Does::ShowWork, Does::EmptyTrash, Does::NewWindow]));
        Menu { name: "atlas-quick-list", row: Vec::new(), parts }
    }

    /// The menu of a drop with the other button.
    #[must_use]
    pub fn dropped(&self) -> Menu {
        let mut parts = self.parts([Does::DropCopy, Does::DropMove, Does::DropLink]);
        parts.push(Part::Rule);
        parts.push(self.part(Does::NeverMind));
        Menu { name: "drop", row: Vec::new(), parts }
    }

    /// The command bar: buttons, and menus of their own. The views and Help
    /// stand at its other end, [`Around::views`] and [`Around::help`].
    #[must_use]
    pub fn bar(&self) -> Vec<Part> {
        let mut parts = vec![self.organize()];
        let has_chosen = !self.chosen.is_empty();
        match self.at {
            // The page that brings in photos has buttons of its own.
            Where::Administrator(_) | Where::Photos(_) => {}
            Where::Trash => parts.extend(self.parts([
                Does::PutBack,
                Does::PutBackTo,
                Does::DeleteForGood,
                Does::EmptyTrash,
            ])),
            Where::Computer => {
                parts.extend(self.opens_drive().into_iter().next());
                parts.extend(self.lets_drive_go());
                if self.drive.is_some_and(|drive| drive.path().is_some()) {
                    parts.push(self.part(Does::WhatUsesSpace));
                }
                if self.phone.is_some() {
                    parts.extend(self.of_pressed([Does::Open]));
                    parts.extend(self.brings_in());
                    parts.push(self.part(Does::Disconnect));
                }
            }
            Where::Folder(_) if has_chosen => {
                parts.push(self.opens());
                if self.two_sides {
                    parts.extend(self.parts([Does::CopyBeside, Does::MoveBeside]));
                } else {
                    parts.push(self.shares());
                    parts.push(self.news());
                }
            }
            Where::Folder(_) => {
                parts.push(self.news());
                parts.extend(self.brings_in());
            }
        }
        parts
    }

    fn organize(&self) -> Part {
        let mut parts = self.parts([Does::Undo, Does::Redo]);
        parts.push(Part::Rule);
        parts.extend(self.parts([Does::SelectAll, Does::SelectByName, Does::SelectOthers]));
        parts.push(Part::Rule);
        parts.push(self.part(Does::TwoSides));
        parts.push(Part::More {
            id: "panes",
            words: t!("file-kit-line-panes"),
            icon: None,
            parts: self.parts([Does::Sidebar, Does::Details]),
        });
        parts.push(self.part(Does::ShowWork));
        parts.push(Part::Rule);
        parts.push(self.part(Does::Settings));
        Part::More { id: "organize", words: t!("file-kit-line-organize"), icon: None, parts }
    }

    /// Opens the folder that is chosen, here or, as goes without saying
    /// again, in a tab or a window of its own.
    fn opens_folder(&self) -> [Part; 3] {
        let there = |does, words| Part::Line(Line { words, ..self.line(does) });
        [
            self.part(Does::Open),
            there(Does::OpenInTab, t!("file-kit-line-in-tab")),
            there(Does::OpenInWindow, t!("file-kit-line-in-window")),
        ]
    }

    /// "Open" of the command bar: for a folder, where.
    fn opens(&self) -> Part {
        match self.chosen {
            [item] if item.is_folder() => Part::More {
                id: "open",
                words: t!("file-kit-line-open"),
                icon: Does::Open.icon(),
                parts: self.opens_folder().into(),
            },
            [item] if item.runs() => self.part(Does::Run),
            _ => self.part(Does::Open),
        }
    }

    fn shares(&self) -> Part {
        Part::More {
            id: "share",
            words: t!("file-kit-line-share"),
            icon: Some("share"),
            parts: self.parts([Does::CopyPath]),
        }
    }

    /// The menu of the views' button. The slider for the sizes between
    /// stands under the views.
    #[must_use]
    pub fn views(&self) -> Menu {
        let mut parts = self.parts(Look::WORDS.map(|(_, look)| Does::Look(look)));
        parts.push(Part::Rule);
        parts.extend([self.sorts(), self.groups(), self.part(Does::ShowHidden), Part::Rule]);
        parts.push(self.part(Does::ViewForAll));
        Menu { name: "views", row: Vec::new(), parts }
    }

    /// The menu of Help.
    #[must_use]
    pub fn help(&self) -> Menu {
        let does = [Does::EveryKey, Does::FindCommand, Does::Handbook];
        Menu { name: "help", row: Vec::new(), parts: self.parts(does) }
    }
}
