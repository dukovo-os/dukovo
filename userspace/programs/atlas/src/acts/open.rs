// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Opening: folders in the pane, in tabs, in windows and beside; files in
//! the programs that open them.
//!
//! A text document opens in the editor nano in a Terminal. A program shows
//! what it is and is never started by a double press. An archive that no app
//! opens shows what is in it. For any other file there is nothing here that
//! opens it, and the window says so.

use std::sync::Arc;

use dukui::prelude::*;
use file_kit::drives::Drive;
use file_kit::kinds::Kind;
use file_kit::list::Item;
use file_kit::names::Name;
use file_kit::places::Where;
use file_kit::wallpaper;
use file_work::split;

use crate::commands::{About, AtlasCommand};
use crate::pane::{Left, Pane, PaneId};
use crate::programs;
use crate::questions::Question;
use crate::tabs::Beside;
use crate::window::Atlas;

/// How many files or folders open at once without a question.
const AT_ONCE: usize = 15;

/// What opens something.
enum Opens {
    /// It is a folder.
    Folder,
    /// It is a link that leads nowhere.
    Broken,
    /// It is a file, which docd hands to the app that opens it.
    File,
}

/// What opens the row `item`.
fn opens(item: &Item) -> Opens {
    match item.kind {
        _ if item.is_folder() => Opens::Folder,
        Kind::BrokenLink => Opens::Broken,
        _ => Opens::File,
    }
}

/// The folder `item` at `path`, a row of the place `at`, as it opens beside
/// that: as the person sees it by themselves, and as of the same moment.
fn folder_at(at: &Where, item: &Item, path: String) -> Where {
    match at {
        Where::Earlier(was) => Where::Earlier(was.child(&item.name)),
        _ => Where::Folder(path),
    }
}

impl Atlas {
    /// The rows that are chosen, each with its path.
    fn chosen_with_paths(&self) -> Vec<(Arc<Item>, String)> {
        let pane = self.used();
        let folder = pane.path().unwrap_or("/");
        pane.chosen_items().into_iter().map(|item| (Arc::clone(&item), item.path(folder))).collect()
    }

    /// The paths that `about` is about.
    pub(super) fn paths_of(&self, about: &About) -> Vec<String> {
        match about {
            About::Chosen => self.chosen_paths(),
            About::Place(place) => place.path().map(str::to_owned).into_iter().collect(),
            About::Drive(device) => {
                let common = self.common.get();
                let path = common.drive(device).and_then(Drive::path);
                path.map(str::to_owned).into_iter().collect()
            }
            About::Lately(path) => vec![path.to_string()],
            About::Tab(tab) => {
                let pane = self.tabs.get(*tab).map(|tab| tab.holds.used());
                pane.and_then(Pane::path).map(str::to_owned).into_iter().collect()
            }
        }
    }

    /// The folders and places that `about` is about.
    fn places_of(&self, about: &About) -> Vec<Where> {
        match about {
            About::Place(place) => vec![place.clone()],
            About::Chosen if self.used().rows().is_some() => {
                let chosen = self.chosen_with_paths().into_iter();
                let at = self.used().place();
                chosen
                    .filter(|(item, _)| item.is_folder())
                    .map(|(item, path)| folder_at(at, &item, path))
                    .collect()
            }
            _ => self.paths_of(about).into_iter().map(Where::Folder).collect(),
        }
    }

    pub(super) fn open(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        if let About::Chosen = about {
            if self.used().chosen().len() > AT_ONCE && self.chooser.is_none() {
                let count = self.used().chosen().len();
                self.question = Some(Question::OpenMany { count });
            } else {
                self.open_chosen(cx);
            }
        } else if let Some(place) = self.places_of(about).into_iter().next() {
            self.use_goes(place, Left::default(), cx);
        }
    }

    /// Opens what is chosen: one folder in the pane, several in tabs.
    pub(crate) fn open_chosen(&mut self, cx: &mut Cx<Atlas>) {
        if self.chooser.is_some() && self.used().rows().is_some() {
            let chosen = self.used().chosen().keys().to_vec();
            self.open_in_chooser(&chosen, cx);
            return;
        }
        self.remember_search(self.used().id(), cx);
        if *self.used().place() == Where::Network {
            match self.place_of(&About::Chosen) {
                Some(path) => self.use_goes(Where::Folder(path), Left::default(), cx),
                None => self.open_computer(&About::Chosen, cx),
            }
            return;
        }
        if *self.used().place() == Where::Computer {
            if let Some(drive) = self.drive_of(&About::Chosen) {
                self.open_drive(&drive, cx);
            } else if let Some(phone) = self.phone_of(&About::Chosen) {
                self.use_goes(Where::Folder(phone), Left::default(), cx);
            }
            return;
        }
        let chosen = self.chosen_with_paths();
        let looked_into = |item: &Item| self.common.get().openers().is_looked_into(item.kind);
        if !chosen.is_empty() && chosen.iter().all(|(item, _)| looked_into(item)) {
            self.preview(cx);
            return;
        }
        let is_one = chosen.len() == 1;
        let files = chosen.into_iter().filter_map(|(item, path)| {
            // An app gets all that it opens at once, in one window.
            self.open_one(&item, path, is_one, cx)
        });
        let files = files.collect();
        self.hand_over(files, None, cx);
    }

    /// The row `key` of the pane `id` was opened.
    pub(crate) fn open_row(&mut self, id: PaneId, key: &Name, cx: &mut Cx<Atlas>) {
        let Some(pane) = self.pane(id) else { return };
        // Drives and computers are no rows of files, and are chosen first.
        if pane.chosen().contains(key) || pane.rows().is_none() {
            self.open(&About::Chosen, cx);
            return;
        }
        if self.chooser.is_some() {
            self.open_in_chooser(&[Arc::clone(key)], cx);
            return;
        }
        if pane.get(key).is_some_and(|item| self.common.get().openers().is_looked_into(item.kind)) {
            self.halves_mut().used_mut().point_to(vec![Arc::clone(key)], cx);
            self.preview(cx);
            return;
        }
        let folder = pane.path().unwrap_or("/");
        if let Some((item, path)) = pane.get(key).map(|item| (Arc::clone(item), item.path(folder)))
            && let Some(file) = self.open_one(&item, path, true, cx)
        {
            self.hand_over(vec![file], None, cx);
        }
    }

    /// The row `key` of the pane `id` opens behind what shows, if it is a
    /// folder.
    pub(crate) fn open_behind(&mut self, id: PaneId, key: &Name, cx: &mut Cx<Atlas>) {
        let Some(pane) = self.pane(id) else { return };
        let folder = pane.path().unwrap_or("/");
        let place = match pane.get(key) {
            Some(item) if item.is_folder() => folder_at(pane.place(), item, item.path(folder)),
            None if key.starts_with('/') => Where::Folder(key.to_string()),
            _ => return,
        };
        self.open_tab(place, Left::default(), Beside::Behind, cx);
    }

    /// Opens the row `item`, which is at `path`, or gives the path back of
    /// a file, which an app is to open.
    pub(crate) fn open_one(
        &mut self,
        item: &Arc<Item>,
        path: String,
        alone: bool,
        cx: &mut Cx<Atlas>,
    ) -> Option<String> {
        let is_past = self.used().was().is_some() && !item.is_folder();
        if is_past || *self.used().place() == Where::Trash {
            // What is in the Trash or from before is looked at, and opened
            // once it is back.
            self.preview(cx);
            return None;
        }
        let folder = split(&path).map_or("/", |(folder, _)| folder);
        let app = self.common.get().apps().get(folder, &item.name).cloned();
        if let Some(app) = app {
            self.trouble = programs::app(&app).err();
            return None;
        }
        match opens(item) {
            Opens::Folder => {
                let there = match self.used().place() {
                    // An administrator's look goes on in what is beneath.
                    Where::Administrator(_) => Where::Administrator(path),
                    at => folder_at(at, item, path),
                };
                if alone {
                    self.use_goes(there, Left::default(), cx);
                } else {
                    self.open_tab(there, Left::default(), Beside::Behind, cx);
                }
            }
            Opens::Broken => self.question = Some(Question::broken(item, path)),
            Opens::File => return Some(path),
        }
        None
    }

    /// Runs the program at `path` in a terminal. One that came from the
    /// network or that nobody may run yet gets the right to be run: the
    /// person has just said so.
    pub(crate) fn run_in_terminal(&mut self, path: &str) {
        let ran = programs::allow(path).and_then(|()| {
            let (folder, name) = split(path).unwrap_or(("/", path));
            programs::terminal(folder, &[&format!("./{name}")])
        });
        self.trouble = ran.err();
    }

    pub(super) fn open_in_tabs(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        for place in self.places_of(about) {
            self.open_tab(place, Left::default(), Beside::Behind, cx);
        }
    }

    pub(super) fn open_in_windows(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        for place in self.places_of(about) {
            self.open_window(place, Left::default(), cx);
        }
    }

    /// Opens the folder at the other side, which is there from then on.
    pub(super) fn open_beside(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        let Some(place) = self.places_of(about).into_iter().next() else { return };
        if let Some(other) = self.halves().other().map(Pane::id) {
            self.go(other, place, Left::default(), cx);
        } else {
            let pane = Pane::at(place, Left::default(), &self.common.get());
            self.halves_mut().put_beside(pane);
            self.wake(cx);
        }
    }

    /// Opens a tab at the folder of each file that is chosen, with it chosen.
    pub(super) fn open_its_folder(&mut self, cx: &mut Cx<Atlas>) {
        for path in self.chosen_paths() {
            self.show_in_folder(&path, cx);
        }
    }

    /// Opens a tab at the folder of the file at `path`, with it chosen.
    pub(crate) fn show_in_folder(&mut self, path: &str, cx: &mut Cx<Atlas>) {
        if let Some((folder, name)) = split(path) {
            let (folder, coming) = (Where::Folder(folder.to_owned()), Left::on(name.into()));
            self.open_tab(folder, coming, Beside::Shown, cx);
        }
    }

    /// Puts the picture that is chosen behind the windows.
    pub(super) fn set_wallpaper(&self, cx: &mut Cx<Atlas>) {
        if let [(_, path)] = &self.chosen_with_paths()[..] {
            let (path, places) = (path.clone(), self.common.get().places().clone());
            cx.spawn_blocking(move || wallpaper::set(&path, &places), AtlasCommand::Papered);
        }
    }

    /// Opens a terminal in the folder that is chosen, or else in the one
    /// shown. One for another computer signs in there.
    pub(super) fn open_in_terminal(&mut self, about: &About, _cx: &mut Cx<Atlas>) {
        if let Some(address) = self.by_ssh(about) {
            self.trouble = programs::sign_in(&address).err();
            return;
        }
        let chosen = self.places_of(&About::Chosen).into_iter().next();
        let folder = match chosen {
            Some(Where::Folder(path)) => Some(path),
            _ => self.used().path().map(str::to_owned),
        };
        if let Some(folder) = folder {
            self.trouble = programs::terminal(&folder, &[]).err();
        }
    }

    /// Says what the file that is chosen is, before it runs or is installed.
    pub(super) fn look_at_chosen(&mut self, cx: &mut Cx<Atlas>) {
        if let [(_, path)] = &self.chosen_with_paths()[..] {
            Atlas::look_first(path.clone(), cx);
        }
    }

    /// Asks which app is to open what is chosen.
    pub(super) fn ask_for_app(&mut self, cx: &mut Cx<Atlas>) {
        let chosen = self.chosen_with_paths().into_iter();
        let files = chosen.map(|(item, path)| (path, item.name.clone(), item.kind));
        self.ask_open_with(files.collect(), cx);
    }

    /// Opens the folder of an app, which a double press does not.
    pub(super) fn look_inside(&mut self, cx: &mut Cx<Atlas>) {
        if let Some(place) = self.places_of(&About::Chosen).into_iter().next() {
            self.use_goes(place, Left::default(), cx);
        }
    }

    /// Goes to the folder of what the link leads to, and chooses it there.
    pub(super) fn show_target(&mut self, cx: &mut Cx<Atlas>) {
        let chosen = self.chosen_with_paths();
        let Some((item, path)) = chosen.first() else { return };
        let Some(leads) = item.facts.as_ref().and_then(|facts| facts.leads.as_ref()) else {
            return;
        };
        let folder = split(path).map_or("/", |(folder, _)| folder);
        let to = crate::address::path::from(folder, &leads.to);
        if let Some((folder, name)) = split(&to) {
            self.use_goes(Where::Folder(folder.to_owned()), Left::on(name.into()), cx);
        }
    }
}
