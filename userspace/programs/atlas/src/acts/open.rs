// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Opening: folders in the pane, in tabs, in windows and beside; files in
//! the programs that open them.
//!
//! A text document opens in the editor nano in a Terminal. A program shows
//! what it is and is never started by a double press. For any other file
//! there is nothing here that opens it, and the window says so.

use std::sync::Arc;

use dukui::prelude::*;
use file_kit::drives::Drive;
use file_kit::kinds::{Class, Kind};
use file_kit::list::Item;
use file_kit::names::Name;
use file_kit::places::Where;
use file_work::split;

use crate::commands::About;
use crate::pane::{Left, Pane, PaneId};
use crate::programs;
use crate::questions::Question;
use crate::tabs::Beside;
use crate::window::Atlas;

/// How many files or folders open at once without a question.
const AT_ONCE: usize = 15;

/// The editor for text.
const EDITOR: &str = "nano";

/// What opens something.
enum Opens {
    /// It is a folder.
    Folder(Where),
    /// It is text, for the editor.
    Text,
    /// It is a program.
    Program,
    /// It is a link that leads nowhere.
    Broken,
    /// Nothing here opens it.
    Nothing,
}

/// What opens the row `item`, which is at `path`.
fn opens(item: &Item, path: &str) -> Opens {
    match item.kind {
        _ if item.is_folder() => Opens::Folder(Where::Folder(path.to_owned())),
        Kind::BrokenLink => Opens::Broken,
        _ if item.runs() => Opens::Program,
        kind if kind.class() == Class::Program => Opens::Program,
        kind if kind.class() == Class::Text => Opens::Text,
        _ => Opens::Nothing,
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
            About::Place(Where::Folder(path) | Where::Administrator(path)) => vec![path.clone()],
            About::Place(_) => Vec::new(),
            About::Drive(device) => {
                let common = self.common.get();
                let path = common.drive(device).and_then(Drive::path);
                path.map(str::to_owned).into_iter().collect()
            }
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
            About::Chosen if *self.used().place() != Where::Computer => {
                let chosen = self.chosen_with_paths().into_iter();
                chosen
                    .filter(|(item, _)| item.is_folder())
                    .map(|(_, path)| Where::Folder(path))
                    .collect()
            }
            _ => self.paths_of(about).into_iter().map(Where::Folder).collect(),
        }
    }

    pub(super) fn open(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        if let About::Chosen = about {
            if self.used().chosen.len() > AT_ONCE {
                let count = self.used().chosen.len();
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
        if *self.used().place() == Where::Computer {
            if let Some(drive) = self.drive_of(&About::Chosen) {
                self.open_drive(&drive, cx);
            }
            return;
        }
        let chosen = self.chosen_with_paths();
        let is_one = chosen.len() == 1;
        for (item, path) in chosen {
            self.open_one(&item, path, is_one, cx);
        }
    }

    /// The row `key` of the pane `id` was opened.
    pub(crate) fn open_row(&mut self, id: PaneId, key: &Name, cx: &mut Cx<Atlas>) {
        let Some(pane) = self.pane(id) else { return };
        if pane.chosen.contains(key) || *pane.place() == Where::Computer {
            self.open(&About::Chosen, cx);
            return;
        }
        let folder = pane.path().unwrap_or("/");
        if let Some((item, path)) = pane.get(key).map(|item| (Arc::clone(item), item.path(folder)))
        {
            self.open_one(&item, path, true, cx);
        }
    }

    /// The row `key` of the pane `id` opens behind what shows, if it is a
    /// folder.
    pub(crate) fn open_behind(&mut self, id: PaneId, key: &Name, cx: &mut Cx<Atlas>) {
        let Some(pane) = self.pane(id) else { return };
        let folder = pane.path().unwrap_or("/");
        if let Some(item) = pane.get(key).filter(|item| item.is_folder()) {
            let place = Where::Folder(item.path(folder));
            self.open_tab(place, Left::default(), Beside::Behind, cx);
        }
    }

    fn open_one(&mut self, item: &Arc<Item>, path: String, alone: bool, cx: &mut Cx<Atlas>) {
        if *self.used().place() == Where::Trash {
            // What is in the Trash is looked at, and opened once it is back.
            self.properties(&About::Chosen, cx);
            return;
        }
        if self.is_app(item) {
            self.trouble = programs::app(&item.name).err();
            return;
        }
        match opens(item, &path) {
            Opens::Folder(there) => {
                let there = match self.used().place() {
                    // An administrator's look goes on in what is beneath.
                    Where::Administrator(_) => Where::Administrator(path),
                    _ => there,
                };
                if alone {
                    self.use_goes(there, Left::default(), cx);
                } else {
                    self.open_tab(there, Left::default(), Beside::Behind, cx);
                }
            }
            Opens::Text => self.read_in_terminal(&path),
            Opens::Program => self.question = Some(Question::program(item, path)),
            Opens::Broken => self.question = Some(Question::broken(item, path)),
            Opens::Nothing => {
                let (name, kind) = (item.name.clone(), item.kind);
                self.question = Some(Question::NothingOpens { name, kind });
            }
        }
    }

    /// Whether the row `item` of the pane in use is an installed app, whose
    /// folder has the name of its bundle.
    fn is_app(&self, item: &Arc<Item>) -> bool {
        let common = self.common.get();
        self.around(&common, self.used(), std::slice::from_ref(item), &[]).is_app()
    }

    /// Opens the text at `path` in the editor.
    pub(crate) fn read_in_terminal(&mut self, path: &str) {
        if let Some((folder, name)) = split(path) {
            // A name that begins with a dash is no option.
            let read = programs::terminal(folder, &[EDITOR, &format!("./{name}")]);
            self.trouble = read.err();
        }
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

    /// Opens a tab at the folder that the file is in, with it chosen.
    pub(super) fn open_its_folder(&mut self, cx: &mut Cx<Atlas>) {
        for path in self.chosen_paths() {
            if let Some((folder, name)) = split(&path) {
                let (folder, coming) = (Where::Folder(folder.to_owned()), Left::on(name.into()));
                self.open_tab(folder, coming, Beside::Shown, cx);
            }
        }
    }

    /// Opens a terminal in the folder that is chosen, or else in the one
    /// shown.
    pub(super) fn open_in_terminal(&mut self, _cx: &mut Cx<Atlas>) {
        let chosen = self.places_of(&About::Chosen).into_iter().next();
        let folder = match chosen {
            Some(Where::Folder(path)) => Some(path),
            _ => self.used().path().map(str::to_owned),
        };
        if let Some(folder) = folder {
            self.trouble = programs::terminal(&folder, &[]).err();
        }
    }

    pub(super) fn ask_to_run(&mut self, _cx: &mut Cx<Atlas>) {
        if let [(item, path)] = &self.chosen_with_paths()[..] {
            self.question = Some(Question::program(item, path.clone()));
        }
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
