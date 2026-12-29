// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sidebar's own things, drives, the Trash as a whole, and the windows
//! that tell more.

use dukui::prelude::*;
use file_kit::names::{self, Name};
use file_kit::paste::path_of;
use file_kit::places::Where;
use file_kit::search::Search;
use file_kit::settings::Change;
use file_work::names::stem_and_ending;
use file_work::plan::{Act, Item as Planned};
use file_work::split;

use crate::commands::{About, AtlasCommand};
use crate::common::CommonCommand;
use crate::held::Held;
use crate::name_sheet::{NameSheet, Names};
use crate::pane::{Left, Pane};
use crate::programs;
use crate::properties::{Of, Properties};
use crate::questions::{InTrash, Question};
use crate::window::{Atlas, Sheet};
use crate::work_window::WorkWindow;
use file_kit::work::Asked;

/// Atlas's page of the settings.
const SETTINGS_PAGE: &str = "atlas";
/// The page of the manual with everything Atlas does.
const MANUAL: &str = "atlas";

impl Atlas {
    fn change(&self, change: Change, cx: &mut Cx<Atlas>) {
        cx.send(&self.common, CommonCommand::Change(change));
    }

    /// Puts the folders that `about` is about at the end of the favorites.
    pub(super) fn add_favorites(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        let paths = match about {
            About::Chosen if self.used().chosen().is_empty() => {
                self.used().path().map(str::to_owned).into_iter().collect()
            }
            _ => self.paths_of(about),
        };
        for path in paths {
            self.change(Change::Favorite { path, before: None }, cx);
        }
    }

    pub(super) fn remove_favorites(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        if let About::Place(Where::Search(search)) = about {
            return self.forget_search(search, cx);
        }
        for path in self.paths_of(about) {
            self.remove_favorite(path, cx);
        }
    }

    pub(crate) fn remove_favorite(&mut self, path: String, cx: &mut Cx<Atlas>) {
        self.change(Change::NoFavorite(path), cx);
    }

    /// Asks for the name that a favorite has in the sidebar alone.
    pub(super) fn rename_favorite(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        if let About::Place(Where::Search(search)) = about {
            return self.rename_search(search, cx);
        }
        let Some(path) = self.paths_of(about).into_iter().next() else { return };
        let common = self.common.get();
        let favorites = &common.files().sidebar.favorites;
        let own = favorites.iter().find(|favorite| favorite.path == path);
        let name = own.and_then(|own| own.name.clone());
        let name = name.unwrap_or_else(|| cx.words(&common.places().words(&path)));
        self.sheet = Some(Sheet::Name(NameSheet::new(Names::Favorite(path), name)));
        cx.focus(NameSheet::FIELD);
    }

    pub(super) fn hide_from_sidebar(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        for path in self.paths_of(about) {
            self.change(Change::Hide(path), cx);
        }
    }

    /// Asks for a name, and chooses what fits as it is typed.
    pub(super) fn ask_for_name(&mut self, cx: &mut Cx<Atlas>) {
        let before = self.used().chosen().keys().to_vec();
        self.sheet = Some(Sheet::Name(NameSheet::new(Names::Choose(before), String::new())));
        cx.focus(NameSheet::FIELD);
    }

    /// Opens the drive with its folders by size, the largest first, each
    /// with a bar for its part of the whole.
    pub(super) fn what_uses_space(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        let path = self.paths_of(about).into_iter().next();
        let place = path.map_or_else(|| self.used().place().clone(), Where::Folder);
        if *self.used().place() != place {
            self.use_goes(place, Left::default(), cx);
        }
        let id = self.used().id();
        self.on_pane(id, |pane, _| pane.show_by_size(cx));
    }

    /// Looks for the largest files in the folder that is open, and below.
    pub(super) fn largest_files(&mut self, cx: &mut Cx<Atlas>) {
        if let Some(folder) = self.used().path() {
            let (id, search) = (self.used().id(), Search::for_largest(folder));
            self.look_for(id, search, cx);
        }
    }

    pub(crate) fn properties(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        let of = match about {
            About::Drive(device) => Some(Of::Drive(device.clone())),
            About::Chosen if *self.used().place() == Where::Computer => {
                self.drive_of(about).map(Of::Drive)
            }
            About::Chosen => {
                let folder = self.used().path().unwrap_or("/").to_owned();
                let items = self.used().chosen_items();
                (!items.is_empty()).then_some(Of::Items { folder, items })
            }
            About::These(_) | About::Folder(_) => None,
            About::Place(_) | About::Tab(_) | About::Lately(_) => {
                self.paths_of(about).into_iter().next().map(|path| Of::Files(vec![path]))
            }
        };
        match of {
            Some(of) => {
                cx.open_window(Properties::window(self.common.clone(), of, self.now));
            }
            None => self.folder_properties(cx),
        }
    }

    pub(super) fn folder_properties(&mut self, cx: &mut Cx<Atlas>) {
        if let Some(path) = self.used().path().map(str::to_owned) {
            let of = Of::at(path, &self.common.get());
            cx.open_window(Properties::window(self.common.clone(), of, self.now));
        }
    }

    pub(super) fn edit_menu(&mut self, _cx: &mut Cx<Atlas>) {
        self.open_settings();
    }

    pub(super) fn settings(&mut self, _cx: &mut Cx<Atlas>) {
        self.open_settings();
    }

    fn open_settings(&mut self) {
        self.trouble = programs::settings(SETTINGS_PAGE).err();
    }

    /// Opens the window with the work under way, or brings it forward.
    pub(super) fn show_work(&mut self, cx: &mut Cx<Atlas>) {
        cx.open_window(WorkWindow::by_hand(self.common.clone()));
    }

    pub(super) fn handbook(&mut self, _cx: &mut Cx<Atlas>) {
        self.trouble = programs::manual(MANUAL).err();
    }

    /// Asks whether all that is in the Trash is to go for good.
    pub(super) fn ask_to_empty(&mut self, _cx: &mut Cx<Atlas>) {
        // The list on the screen has counted the folders in it, but has not
        // all of the Trash while something is typed that its rows are to fit.
        let pane = self.used();
        let has_all = *pane.place() == Where::Trash && pane.sifted().is_empty();
        let rows = pane.rows().filter(|_| has_all);
        let there = rows.or(self.sidebar.trash()).map(InTrash::of);
        self.asks(Question::Empty { drive: None, there });
    }

    /// Takes the files at `paths` off the list of recent files, or all that
    /// are in it if none is named. The list says itself that they are gone.
    pub(crate) fn forget(&self, paths: Vec<String>, cx: &mut Cx<Atlas>) {
        let docd = self.common.get().docd().clone();
        cx.spawn(async move { docd.forget(paths).await }, AtlasCommand::Forgot);
    }

    /// Empties the Trash, or all of it that is on the drive attached at
    /// `drive`.
    pub(crate) fn empty_now(&mut self, drive: Option<String>, cx: &mut Cx<Atlas>) {
        let rows = self.rows_of_trash(drive.as_deref());
        let asked = Asked::new(&Act::Empty, &[], Where::Trash).of_rows(rows);
        let told = self.common.get().docd().empty_trash(drive);
        self.follow_work(asked, told, cx);
    }

    /// The rows of the Trash that lie on the drive attached at `drive`, or
    /// all of them, if the Trash is on the screen.
    fn rows_of_trash(&self, drive: Option<&str>) -> Vec<Name> {
        let pane = self.halves().iter().find(|pane| *pane.place() == Where::Trash);
        let Some(rows) = pane.and_then(Pane::rows) else { return Vec::new() };
        // What says no drive is on the main disk.
        let goes = |key: &&Name| {
            let trashed = rows.get(key).and_then(|item| item.trashed.as_ref());
            drive.is_none_or(|drive| {
                trashed.is_some_and(|its| its.drive.as_deref().unwrap_or("/") == drive)
            })
        };
        rows.keys().iter().filter(goes).cloned().collect()
    }

    /// Asks which file or folder the link that is `held` is to lead to: a
    /// name with an ending is a file's.
    pub(crate) fn ask_where_link_leads(&mut self, held: &Held, cx: &mut Cx<Atlas>) {
        let [item] = &held.rows[..] else { return };
        let Some(leads) = item.facts.as_ref().and_then(|facts| facts.leads.as_ref()) else {
            return;
        };
        let Some(link) = held.planned(|_| None).pop() else { return };
        let title = t!("atlas-choose-target", name = names::shown(&item.name).into_owned());
        let then =
            move |to: Option<FileRef>| AtlasCommand::PointLink(link, to.as_ref().and_then(path_of));
        self.asks_for_file = true;
        let name = split(&leads.to).map_or(&*leads.to, |(_, name)| name);
        if stem_and_ending(name).1.is_empty() {
            cx.choose_folder(FolderRequest::new().title(title), then);
        } else {
            cx.choose_file(FileRequest::open().title(title), then);
        }
    }

    /// The link `link` is to lead to `to`.
    pub(crate) fn point_link(&mut self, link: Planned, to: Option<String>, cx: &mut Cx<Atlas>) {
        if let Some(to) = to {
            self.ask(&Act::Point(to), vec![link], cx);
        }
    }
}
