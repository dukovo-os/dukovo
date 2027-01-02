// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menus, one function for each. Which lines a menu has, and in which
//! order, is read off here; what a line says and whether it can be used is
//! [`Around::line`]'s.

use dukui::{Text, t};
use file_work::network;
use file_work::phones::Kind;
use settings_file::files::Look;

use super::{Around, Does, Line, Menu, Part, Template, tidy};
use crate::archives;
use crate::drives::Drive;
use crate::list::{There, What};
use crate::network::words;
use crate::opening::is_line;
use crate::order::{Column, Groups};
use crate::places::{Where, computer_of};
use crate::wallpaper;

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
/// Those of what was found.
const SEARCH_COLUMNS: [Column; 6] =
    [Column::Best, Column::Name, Column::Folder, Column::Changed, Column::Kind, Column::Size];

/// Those of the recent files.
const RECENT_COLUMNS: [Column; 6] =
    [Column::Opened, Column::Name, Column::Folder, Column::Changed, Column::Kind, Column::Size];

/// Those of the folders that others share.
const SHARED_COLUMNS: [Column; 3] = [Column::Name, Column::Owner, Column::Changed];

/// The groups, in the order of the menu.
const GROUPS: [Groups; 5] = [Groups::No, Groups::Name, Groups::Kind, Groups::Day, Groups::Size];

/// What the files at `at` can be sorted by, in the order of the menus.
fn columns(at: &Where) -> &'static [Column] {
    match at {
        Where::Trash => &TRASH_COLUMNS,
        Where::Search(_) => &SEARCH_COLUMNS,
        Where::Recent => &RECENT_COLUMNS,
        Where::Shared => &SHARED_COLUMNS,
        _ => &COLUMNS,
    }
}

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
            (Where::Earlier(_), [_, ..]) => self.in_the_past(),
            (Where::Computer, _) if self.drive.is_some() => self.drive(),
            (Where::Computer, _) if self.phone.is_some() => self.phone(),
            (Where::Computer, _) => self.computer(),
            (Where::Network, _) => self.network(),
            (_, []) => self.empty_part(),
            (_, [_]) => self.one(),
            _ => self.several(),
        }
    }

    /// The row of pictures of a file's menu.
    fn row(&self) -> Vec<Line> {
        let shares = matches!(self.chosen, [item] if item.is_folder());
        let does = [Does::Cut, Does::Copy, Does::Rename]
            .into_iter()
            .chain(shares.then_some(Does::Share))
            .chain([Does::Trash]);
        does.map(|does| self.line(does)).collect()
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
        if archives::unpacks(item.kind) {
            parts.extend(self.parts([Does::ExtractHere, Does::ExtractTo]));
            parts.push(Part::Rule);
        }
        let name = if item.is_folder() {
            parts.extend(self.opens_folder());
            parts.extend(self.parts([Does::OpenBeside, Does::OpenInTerminal]));
            "folder"
        } else if item.runs() {
            parts.extend([self.part(Does::Run), self.open_with()]);
            parts.push(self.part(Does::OpenInTerminal));
            "program"
        } else if item.installs() {
            parts.extend([self.part(Does::Install), self.open_with()]);
            "file"
        } else {
            parts.extend([self.part(Does::Open), self.open_with()]);
            "file"
        };
        parts.push(self.part(Does::Preview));
        if self.at.gathers() {
            parts.push(self.part(Does::OpenItsFolder));
        }
        if *self.at == Where::Recent {
            parts.push(self.part(Does::TakeOffList));
        }
        match item.there() {
            Some(There::Nothing) => parts.push(self.part(Does::PointElsewhere)),
            Some(_) => parts.push(self.part(Does::ShowTarget)),
            None => {}
        }
        if wallpaper::can_be(item.kind) {
            parts.push(self.part(Does::Wallpaper));
        }
        parts.extend(self.added());
        parts.push(Part::Rule);
        if item.is_folder() {
            parts.push(self.part(Does::PasteInto));
        }
        parts.extend(self.parts([Does::CopyPath, Does::Compress]));
        if self.is_favorite() {
            parts.push(self.part(Does::RemoveFavorite));
        } else if self.has_room_for_favorite() {
            parts.push(self.part(Does::AddFavorite));
        }
        parts.push(self.part(Does::EarlierVersions));
        parts.push(self.more(!item.is_folder()));
        parts.extend(self.end(Does::Properties));
        Menu { name, row: self.row(), parts }
    }

    /// The menu of several files.
    fn several(&self) -> Menu {
        let mut parts = self.parts([Does::Open]);
        if self.chosen.iter().all(|item| item.what == What::File) {
            parts.push(self.open_with());
        }
        parts.push(self.part(Does::Preview));
        if *self.at == Where::Recent {
            parts.push(self.part(Does::TakeOffList));
        }
        parts.extend(self.added());
        parts.push(Part::Rule);
        if self.chosen.iter().all(|item| archives::unpacks(item.kind)) {
            parts.extend(self.parts([Does::ExtractHere, Does::ExtractTo]));
        }
        parts.push(self.part(Does::Compress));
        parts.extend(self.parts([Does::NewFolderWithThese, Does::Rename, Does::CopyPath]));
        parts.push(self.more(false));
        parts.extend(self.end(Does::Properties));
        Menu { name: "several-files", row: self.row(), parts }
    }

    /// "Open with": the apps that open what is chosen, and a window that has
    /// them all.
    fn open_with(&self) -> Part {
        let words = t!("file-kit-line-open-with");
        Part::More { id: "open-with", words, icon: None, parts: self.apps() }
    }

    /// The lines that apps add for what is chosen (ADR 1291), under a rule.
    fn added(&self) -> Vec<Part> {
        let lines = self.openers.iter().filter(|opener| is_line(&opener.launcher));
        let lines = self.parts(lines.map(|line| Does::OpenWith(line.launcher.clone())));
        let rule = (!lines.is_empty()).then_some(Part::Rule);
        rule.into_iter().chain(lines).collect()
    }

    fn apps(&self) -> Vec<Part> {
        let apps = self.openers.iter().filter(|opener| !is_line(&opener.launcher));
        let mut parts = self.parts(apps.map(|app| Does::OpenWith(app.launcher.clone())));
        if !parts.is_empty() {
            parts.push(Part::Rule);
        }
        parts.push(self.part(Does::OpenWithOther));
        parts
    }

    /// The menu of the window that shows the one file chosen; with its folder
    /// where the file `is_elsewhere` than in the folder it was asked from.
    #[must_use]
    pub fn previewed(&self, is_elsewhere: bool) -> Menu {
        let is_picture = self.chosen.iter().any(|item| wallpaper::can_be(item.kind));
        let mut parts = Vec::new();
        let is_past = matches!(self.at, Where::Earlier(_));
        if *self.at != Where::Trash && !is_past {
            parts.extend(self.unpacking_menu().parts);
            parts.push(Part::Rule);
            parts.push(self.part(Does::Open));
            if self.chosen.iter().all(|item| item.what == What::File) {
                parts.push(self.open_with());
            }
            parts.push(Part::Rule);
        }
        parts.extend(self.parts([Does::Copy, Does::CopyPath]));
        if is_picture {
            parts.push(self.part(Does::Wallpaper));
        }
        if is_elsewhere && !is_past {
            parts.extend([Part::Rule, self.part(Does::OpenItsFolder)]);
        }
        tidy(&mut parts);
        Menu { name: "preview", row: Vec::new(), parts }
    }

    /// The ways to unpack the one file chosen, none if it is no archive.
    #[must_use]
    pub fn unpacking_menu(&self) -> Menu {
        let is_archive = self.chosen.iter().any(|item| archives::unpacks(item.kind));
        let does = is_archive.then_some([Does::ExtractHere, Does::ExtractTo]);
        let parts = self.parts(does.into_iter().flatten());
        Menu { name: "preview", row: Vec::new(), parts }
    }

    /// The apps that open the one file chosen, and a window that has them
    /// all.
    #[must_use]
    pub fn openers_menu(&self) -> Menu {
        Menu { name: "preview", row: Vec::new(), parts: self.apps() }
    }

    /// "More", with "Use as a template" for a file.
    fn more(&self, is_file: bool) -> Part {
        let mut parts = vec![
            self.sent("copy-to", t!("file-kit-line-copy-to-one"), Does::CopyInto, Does::CopyTo),
            self.sent("move-to", t!("file-kit-line-move-to-one"), Does::MoveInto, Does::MoveTo),
        ];
        parts.extend(self.parts([Does::Duplicate, Does::MakeLink, Does::PutOnDesktop]));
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
        if let Where::Search(_) = self.at {
            parts.extend(self.parts([Does::Undo, Does::SelectAll]));
            return Menu { name: "search-empty-part", row: Vec::new(), parts };
        }
        if *self.at == Where::Shared {
            parts.push(self.part(Does::SelectAll));
            return Menu { name: "shared-empty-part", row: Vec::new(), parts };
        }
        if *self.at == Where::Recent {
            parts.extend(self.parts([Does::Undo, Does::SelectAll]));
            parts.push(Part::Rule);
            parts.push(self.part(Does::ClearList));
            return Menu { name: "recent-empty-part", row: Vec::new(), parts };
        }
        if let Where::Earlier(_) = self.at {
            parts.push(self.part(Does::SelectAll));
            return Menu { name: "earlier-empty-part", row: Vec::new(), parts };
        }
        parts.extend(self.news());
        parts.extend(self.parts([Does::Paste, Does::PasteLink, Does::Undo]));
        parts.push(Part::Rule);
        parts.extend(self.parts([Does::SelectAll, Does::OpenInTerminal, Does::EarlierVersions]));
        parts.extend(self.end(Does::FolderProperties));
        Menu { name: "folder-empty-part", row: Vec::new(), parts }
    }

    /// The menu of what is chosen in the Trash.
    fn in_trash(&self) -> Menu {
        let mut parts = self.parts([Does::Preview, Does::PutBack, Does::PutBackTo]);
        parts.push(Part::Rule);
        parts.push(self.part(Does::DeleteForGood));
        parts.push(Part::Rule);
        parts.push(self.part(Does::Properties));
        Menu { name: "trashed", row: Vec::new(), parts }
    }

    /// The menu of what is chosen in a folder as it was.
    fn in_the_past(&self) -> Menu {
        let mut parts = Vec::new();
        if let [folder] = self.chosen
            && folder.is_folder()
        {
            parts.extend(self.opens_folder());
        }
        parts.extend(self.parts([Does::Preview, Does::PutBack]));
        parts.push(Part::Rule);
        parts.push(self.part(Does::Copy));
        parts.push(self.sent(
            "copy-to",
            t!("file-kit-line-copy-to-one"),
            Does::CopyInto,
            Does::CopyTo,
        ));
        parts.push(self.part(Does::CopyPath));
        parts.push(Part::Rule);
        parts.push(self.part(Does::Properties));
        Menu { name: "earlier", row: Vec::new(), parts }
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
        let mut parts = self.parts(columns(self.at).iter().map(|&column| Does::Sort(column)));
        parts.push(Part::Rule);
        parts.extend(self.parts([Does::Down(false), Does::Down(true)]));
        let words = t!("file-kit-line-sort");
        Part::More { id: "sort", words, icon: Some("view-sort"), parts }
    }

    /// "Group", with what groups can be made by.
    fn groups(&self) -> Part {
        let found = matches!(self.at, Where::Search(_)).then_some(Groups::Found);
        let parts = self.parts(found.into_iter().chain(GROUPS).map(Does::Group));
        Part::More { id: "group", words: t!("file-kit-line-group"), icon: None, parts }
    }

    /// "New", with a folder, the system's templates and the person's own. A
    /// computer's folder has none: it holds what the computer shares.
    #[must_use]
    pub fn news(&self) -> Option<Part> {
        if matches!(self.at, Where::Folder(path) if computer_of(path).is_some()) {
            return None;
        }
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
        let words = t!("file-kit-line-new");
        Some(Part::More { id: "new", words, icon: Some("list-add"), parts })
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
        parts.extend(self.end(Does::Properties));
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

    /// The menu of Network: of the place or the computer that is chosen
    /// there, or of its empty part.
    fn network(&self) -> Menu {
        if self.place.is_some() {
            return self.place();
        }
        if self.computer.is_some() {
            let mut parts = self.of_pressed([Does::Open, Does::OpenInTab, Does::OpenInWindow]);
            parts.extend(self.signs_in());
            parts.extend([Part::Rule, self.part(Does::CopyAddress)]);
            return Menu { name: "other-computer", row: Vec::new(), parts };
        }
        let parts = self.parts([Does::Connect, Does::ReadAgain]);
        Menu { name: "network-empty-part", row: Vec::new(), parts }
    }

    /// The menu of a place on another computer, in Network and in the
    /// sidebar.
    #[must_use]
    pub fn place(&self) -> Menu {
        let mut parts = self.of_pressed([Does::Open, Does::OpenInTab, Does::OpenInWindow]);
        parts.extend(self.signs_in());
        parts.push(Part::Rule);
        parts.push(self.part(Does::Disconnect));
        parts.extend(match self.place {
            Some(place) if place.is_kept => self.parts([Does::RenameHere, Does::Forget]),
            _ => self.parts([Does::KeepPlace]),
        });
        parts.extend([Part::Rule, self.part(Does::CopyAddress)]);
        Menu { name: "network-place", row: Vec::new(), parts }
    }

    /// The line that signs in to the other computer in a terminal, which one
    /// lets people do that lets them in by SSH.
    fn signs_in(&self) -> Option<Part> {
        let is_ssh = match (self.place, self.computer) {
            (Some(place), _) => place.address.kind == network::Kind::Sftp,
            (None, Some(computer)) => words::by_ssh(computer).is_some(),
            (None, None) => false,
        };
        is_ssh.then(|| self.part(Does::OpenInTerminal))
    }

    /// The menu of Network's heading in the sidebar.
    #[must_use]
    pub fn sidebar_network(&self) -> Menu {
        let mut parts = self.of_pressed([Does::Open, Does::OpenInTab, Does::OpenInWindow]);
        parts.extend([Part::Rule, self.part(Does::Connect)]);
        Menu { name: "sidebar-network", row: Vec::new(), parts }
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
        let mut parts = self.parts([
            Does::NewTab,
            Does::PinTab,
            Does::DuplicateTab,
            Does::TabLeft,
            Does::TabRight,
            Does::TabToWindow,
            beside,
        ]);
        parts.push(Part::Rule);
        parts.extend(self.parts([Does::CloseTab, Does::CloseOthers, Does::Reopen]));
        Menu { name: "tab", row: Vec::new(), parts }
    }

    /// The menu of the header of a column. The name always shows.
    #[must_use]
    pub fn header(&self) -> Menu {
        // What fits best is an order and shows nothing.
        let others =
            columns(self.at).iter().filter(|column| !matches!(column, Column::Name | Column::Best));
        let mut parts = self.parts(others.map(|&column| Does::ShowColumn(column)));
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

    /// The menu of a search that is kept among the favorites.
    #[must_use]
    pub fn kept_search(&self) -> Menu {
        Menu { name: "kept-search", ..self.favorite() }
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

    /// The menu of the recent files in the sidebar. The list is cleared
    /// where one sees what is in it.
    #[must_use]
    pub fn sidebar_recent(&self) -> Menu {
        let parts = self.of_pressed([Does::Open, Does::OpenInTab, Does::OpenInWindow]);
        Menu { name: "sidebar-recent", row: Vec::new(), parts }
    }

    /// The menu of a file in the row above the home folder.
    #[must_use]
    pub fn recent_row(&self) -> Menu {
        let line = |does| self.part(does);
        let parts = vec![
            line(Does::Open),
            self.shows_in_its_folder(),
            Part::Rule,
            line(Does::TakeOffList),
            line(Does::Properties),
        ];
        Menu { name: "recent-row", row: Vec::new(), parts }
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
        if let Where::Earlier(_) = self.at {
            // It stands beside no goals here, so its words say what is done.
            let words = t!("file-kit-line-copy-to-asks");
            let copies = Part::Line(Line { words, ..self.line(Does::CopyTo) });
            return vec![self.part(Does::PutBack), copies, self.part(Does::Preview)];
        }
        let mut parts = vec![self.organize()];
        let has_chosen = !self.chosen.is_empty();
        match self.at {
            // The page that brings in photos has buttons of its own.
            Where::Administrator(_) | Where::Earlier(_) | Where::Photos(_) => {}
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
            Where::Network => {
                if self.place.is_some() || self.computer.is_some() {
                    parts.extend(self.of_pressed([Does::Open]));
                }
                parts.push(self.part(Does::Connect));
                if self.place.is_some() {
                    parts.push(self.part(Does::Disconnect));
                }
            }
            Where::Shared => parts.extend(has_chosen.then(|| self.opens())),
            Where::Search(_) => parts.push(self.shows_in_its_folder()),
            Where::Recent => {
                parts.extend(has_chosen.then(|| self.opens()));
                parts.push(self.shows_in_its_folder());
                parts.push(self.part(Does::TakeOffList));
            }
            // A computer's page has its shares and nothing else: nothing is
            // made, shared or brought in there.
            Where::Folder(path) if computer_of(path).is_some() => {
                parts.extend(has_chosen.then(|| self.opens()));
            }
            Where::Folder(_) if has_chosen => {
                parts.push(self.opens());
                if self.two_sides {
                    parts.extend(self.parts([Does::CopyBeside, Does::MoveBeside]));
                } else {
                    parts.push(self.shares());
                    parts.extend(self.news());
                }
            }
            Where::Folder(_) => {
                parts.extend(self.news());
                parts.extend(self.brings_in());
            }
        }
        if self.by_size {
            parts.push(self.part(Does::LargestFiles));
        }
        parts
    }

    /// The button that leads to the folder of what was found, which is not
    /// called by "its folder" alone where no menu of the file is around it.
    fn shows_in_its_folder(&self) -> Part {
        let words = t!("file-kit-line-show-in-its-folder");
        Part::Line(Line { words, ..self.line(Does::OpenItsFolder) })
    }

    fn organize(&self) -> Part {
        let mut parts = self.parts([Does::Undo, Does::Redo]);
        parts.push(Part::Rule);
        parts.extend(self.parts([
            Does::SelectAll,
            Does::SelectByName,
            Does::SelectKind,
            Does::SelectOthers,
        ]));
        parts.push(Part::Rule);
        parts.push(self.part(Does::TwoSides));
        parts.push(Part::More {
            id: "panes",
            words: t!("file-kit-line-panes"),
            icon: Some("details-pane"),
            parts: self.parts([Does::Sidebar, Does::Details, Does::PreviewPane, Does::RecentRow]),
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

    /// "Open" of the command bar: for a folder, where, and for files, with
    /// which app.
    fn opens(&self) -> Part {
        match self.chosen {
            [item] if item.is_folder() => Part::More {
                id: "open",
                words: t!("file-kit-line-open"),
                icon: Does::Open.icon(),
                parts: self.opens_folder().into(),
            },
            [item] if item.runs() => self.part(Does::Run),
            [item] if item.installs() => self.part(Does::Install),
            chosen if chosen.iter().all(|item| item.what == What::File) => Part::More {
                id: "open",
                words: t!("file-kit-line-open"),
                icon: Does::Open.icon(),
                parts: self.apps(),
            },
            _ => self.part(Does::Open),
        }
    }

    fn shares(&self) -> Part {
        Part::More {
            id: "share",
            words: t!("file-kit-line-share"),
            icon: Some("share"),
            parts: self.parts([Does::ShareWithPeople, Does::ShareOnNetwork, Does::CopyPath]),
        }
    }

    /// The menu of the views' button. The slider for the sizes between
    /// stands under the views.
    #[must_use]
    pub fn views(&self) -> Menu {
        let mut parts = self.parts(Look::WORDS.map(|(_, look)| Does::Look(look)));
        parts.push(Part::Rule);
        parts.extend([self.sorts(), self.groups(), self.part(Does::ShowHidden)]);
        if !self.at.gathers() {
            parts.extend([Part::Rule, self.part(Does::ViewForAll)]);
        }
        Menu { name: "views", row: Vec::new(), parts }
    }

    /// The menu of Help.
    #[must_use]
    pub fn help(&self) -> Menu {
        let does = [Does::EveryKey, Does::FindCommand, Does::Handbook];
        Menu { name: "help", row: Vec::new(), parts: self.parts(does) }
    }
}
