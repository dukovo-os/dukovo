// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Looking for files: what the field over a window and the buttons under it
//! do.
//!
//! What is looked for is a place, as a folder is one: the first letter goes
//! there, and Back gives the folder as it was. Each further letter changes
//! the place in its stead, so that a word is one step of the way and not one
//! for each letter.

use std::sync::Arc;

use dukui::Cx;
use file_kit::order::Band;
use file_kit::places::Where;
use file_kit::search::{Search, Within};
use file_kit::settings::Change;
use finding::class::Class;
use finding::when::When;

use crate::commands::AtlasCommand;
use crate::common::{Common, CommonCommand};
use crate::history::Along;
use crate::name_sheet::{NameSheet, Names};
use crate::pane::{Pane, PaneId};
use crate::window::{Atlas, Sheet};

/// The field of a window for what to look for, for the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SearchField;

/// What is said about what a pane looks for.
#[derive(Clone, Debug, PartialEq)]
pub enum OnSearch {
    /// This is in the field.
    Typed(String),
    /// Enter: on to what was found.
    Enter,
    /// Escape: back to the folder as it was.
    Leave,
    /// It is to look this far.
    Within(Within),
    /// Only files of this kind fit, or any.
    Kind(Option<Class>),
    /// Only files that were changed then fit, or any.
    Changed(Option<When>),
    /// Only files of about this size fit, or any.
    Size(Option<Band>),
    /// It looks inside files, too, or at names alone.
    Inside(bool),
    /// It is to read the files that are in no index, however long that
    /// takes.
    Read,
    /// It is to look at what it leaves out, too.
    ThereToo,
    /// It is to stop.
    Stop,
    /// It is to be kept among the favorites.
    Keep,
}

/// What a search leaves out that the person may have meant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LeftOut {
    /// Whether hidden files are.
    pub hidden: bool,
    /// The devices of the drives that are.
    pub drives: Vec<String>,
}

impl LeftOut {
    /// What `search` leaves out. The other drives are something else than a
    /// folder that the person chose to look in alone.
    #[must_use]
    pub fn of(search: &Search, common: &Common) -> LeftOut {
        let looks_in = search.folders(common.places().home());
        let is_apart = |path: &str| {
            let first = &looks_in[0];
            let is_in = |folder: &String| path == folder || file_work::is_in(path, folder);
            let through = looks_in[1..].iter().any(is_in);
            !through && (!is_in(first) || finding::walk::is_far(path))
        };
        let drives = common.drives().all().iter();
        let drives = drives.filter(|drive| drive.path().is_some_and(|path| is_apart(path)));
        let drives = drives.filter(|drive| drive.path() != Some("/"));
        LeftOut {
            hidden: !search.hidden && !search.question().finds_hidden(),
            drives: match search.within {
                Within::Folder => Vec::new(),
                _ => drives.map(|drive| drive.said.device.clone()).collect(),
            },
        }
    }

    /// Whether it is nothing.
    #[must_use]
    pub fn is_nothing(&self) -> bool {
        !self.hidden && self.drives.is_empty()
    }
}

impl Pane {
    /// What it looks for, if it does.
    #[must_use]
    pub fn search(&self) -> Option<&Arc<Search>> {
        match self.place() {
            Where::Search(search) => Some(search),
            _ => None,
        }
    }
}

impl Atlas {
    /// Goes to the field for what to look for.
    pub(crate) fn turn_to_search(&mut self, cx: &mut Cx<Atlas>) {
        cx.focus(SearchField);
    }

    /// Something was said about what the pane `id` looks for.
    pub(crate) fn searched(&mut self, id: PaneId, said: OnSearch, cx: &mut Cx<Atlas>) {
        let Some(pane) = self.pane(id) else { return };
        let mut search = Search::begun_at(pane.place(), self.common.get().places());
        match said {
            OnSearch::Typed(typed) if *pane.place() == Where::Trash => {
                return self.on_pane(id, |pane, _| pane.sift(typed, cx));
            }
            OnSearch::Typed(typed) => search.typed = typed,
            OnSearch::Within(within) => search.within = within,
            OnSearch::Kind(kind) => search.set_kind(kind),
            OnSearch::Changed(when) => search.set_changed(when),
            OnSearch::Size(size) => search.set_size(size),
            OnSearch::Inside(inside) => (search.inside, search.reads) = (inside, false),
            OnSearch::Read => search.reads = true,
            OnSearch::ThereToo => {
                let common = self.common.get();
                let left_out = LeftOut::of(&search, &common);
                let drives = left_out.drives.iter().filter_map(|device| common.drive(device));
                search.also.extend(drives.filter_map(|drive| Some(drive.path()?.to_owned())));
                search.hidden = true;
            }
            OnSearch::Enter => return self.turn_to_found(id, cx),
            OnSearch::Leave => return self.leave_search(id, true, cx),
            OnSearch::Stop => {
                if let Some(rows) = pane.rows() {
                    rows.end_search();
                }
                return;
            }
            OnSearch::Keep => return self.ask_to_keep(&search, cx),
        }
        if search.is_empty() && search.typed.trim().is_empty() {
            self.leave_search(id, false, cx);
        } else {
            self.look_for(id, search, cx);
        }
    }

    /// The pane `id` looks for `search` from now on, and the keyboard stays
    /// where it is.
    pub(crate) fn look_for(&mut self, id: PaneId, search: Search, cx: &mut Cx<Atlas>) {
        self.on_pane(id, |pane, with| pane.look_for(Arc::new(search), with, cx));
    }

    /// The person found what they looked for in the pane `id`, or wants to
    /// see it: that is worth remembering, and no letter on the way there.
    pub(crate) fn remember_search(&self, id: PaneId, cx: &mut Cx<Atlas>) {
        if let Some(search) = self.pane(id).and_then(Pane::search) {
            cx.send(&self.common, CommonCommand::LookedFor(search.typed.clone()));
        }
    }

    /// Puts the keyboard in what the pane `id` found, on the first of it.
    fn turn_to_found(&mut self, id: PaneId, cx: &mut Cx<Atlas>) {
        self.remember_search(id, cx);
        let Some(pane) = self.pane_mut(id) else { return };
        if pane.chosen().is_empty()
            && let Some(first) = pane.keys().first().cloned()
        {
            pane.chosen_mut().select(first);
        }
        cx.focus(pane.list());
    }

    /// The pane `id` goes back to where it was before it looked for
    /// anything. The keyboard goes `into_files`, or stays in the field.
    fn leave_search(&mut self, id: PaneId, into_files: bool, cx: &mut Cx<Atlas>) {
        self.on_pane(id, |pane, with| match pane.search() {
            Some(search) => {
                let folder = search.folder.clone();
                pane.end_search(Where::Folder(folder), with, cx);
            }
            None => pane.sift(String::new(), cx),
        });
        if into_files && let Some(pane) = self.pane(id) {
            cx.focus(pane.list());
        }
    }

    /// Whether a pane that looks for something also shows hidden files is
    /// for that search alone.
    pub(crate) fn toggle_hidden_found(&mut self, search: &Search, cx: &mut Cx<Atlas>) {
        let mut search = search.clone();
        search.hidden = !search.hidden;
        self.look_for(self.used().id(), search, cx);
    }

    /// Asks for the name by which `search` is kept. One that is kept already
    /// has it in the field.
    fn ask_to_keep(&mut self, search: &Search, cx: &mut Cx<Atlas>) {
        let common = self.common.get();
        let kept = search.kept(String::new(), common.places().home());
        let own = common.kept_search(search).map(|its| its.name.clone());
        let name = own.unwrap_or_else(|| search.typed.trim().to_owned());
        self.sheet = Some(Sheet::Name(NameSheet::new(Names::Keep(kept), name)));
        cx.focus(NameSheet::FIELD);
    }

    /// Asks for another name for `search`, which is kept.
    pub(crate) fn rename_search(&mut self, search: &Search, cx: &mut Cx<Atlas>) {
        let common = self.common.get();
        let Some(kept) = common.kept_search(search) else { return };
        let name = kept.name.clone();
        self.sheet = Some(Sheet::Name(NameSheet::new(Names::Search(name.clone()), name)));
        cx.focus(NameSheet::FIELD);
    }

    /// Keeps `search` no longer.
    pub(crate) fn forget_search(&mut self, search: &Search, cx: &mut Cx<Atlas>) {
        let name = self.common.get().kept_search(search).map(|its| its.name.clone());
        if let Some(name) = name {
            cx.send(&self.common, CommonCommand::Change(Change::NoSearch(name)));
        }
    }
}

impl Common {
    /// The search among those that are kept which is `search`.
    #[must_use]
    pub fn kept_search(&self, search: &Search) -> Option<&settings_file::files::Kept> {
        let home = self.places().home();
        let its = search.kept(String::new(), home);
        let mut kept = self.files().search.kept.iter();
        kept.find(|one| settings_file::files::Kept { name: String::new(), ..(*one).clone() } == its)
    }
}

/// What the pane `id` says of its search.
pub(crate) fn says(id: PaneId, said: OnSearch) -> AtlasCommand {
    AtlasCommand::Pane(id, crate::commands::Said::Search(said))
}

impl Pane {
    /// Goes back to where it was before it looked for anything, or to
    /// `folder` if it began with that.
    fn end_search(&mut self, folder: Where, with: crate::pane::With<'_>, cx: &mut Cx<Atlas>) {
        let is_folder = |place: &Where| !matches!(place, Where::Search(_));
        let passed = self.history().list(Along::Back).position(is_folder);
        match passed {
            Some(passed) => self.step(Along::Back, passed + 1, with, cx),
            None => self.come_to(folder, with, cx),
        }
    }
}
