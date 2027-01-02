// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of a folder, in the view that it has.
//!
//! What a person can do with a file is the same in each view ([`files!`]);
//! a view says only where the files stand and what is written beside them.

mod browser;
pub mod cells;
pub mod columns;
mod content;
mod details;
mod icons;
mod list;
mod tiles;

use std::sync::Arc;

use dukui::Selecting;
use dukui::prelude::*;
use file_kit::list::Item;
use file_kit::menus::Around;
use file_kit::names::Name;
use file_kit::order::Group;
use file_kit::places::Where;
use settings_file::files::{Look, When};

use crate::commands::{About, AtlasCommand, OnList};
use crate::listed::{ListId, Listed};
use crate::pane::{Pane, PaneId};
use crate::parts;
use crate::window::Atlas;
use file_kit::folder_lines::keep_offered;

/// The files of `pane`, as its view shows them.
pub fn shown(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let files = match pane.view().look {
        Look::ExtraLarge | Look::Large | Look::Medium | Look::Small => icons::icons(atlas, pane),
        Look::List => list::list(atlas, pane),
        Look::Details => details::details(atlas, pane),
        Look::Columns => return browser::browser(atlas, pane),
        Look::Tiles => tiles::tiles(atlas, pane),
        Look::Content => content::content(atlas, pane),
    };
    let (name, _) = parts::name_of(pane, atlas.common.get().places(), atlas.now);
    named(atlas, pane, pane.own(), files.accessible_name(name))
}

/// `files`, which show `list` of `pane`, with their name and their menu.
fn named(
    atlas: &Atlas,
    pane: &Pane,
    list: &Listed,
    files: Element<AtlasCommand>,
) -> Element<AtlasCommand> {
    let (id, used) = (pane.id(), atlas.used());
    let files = files.id(list.id()).context_menu(move |atlas: &Atlas| atlas.files_menu(id));
    if list.id() == used.list() && atlas.begins_in_files() { files.initial_focus() } else { files }
}

impl Atlas {
    /// The menu of what is chosen in the pane `id`, or else of its folder.
    fn files_menu(&self, id: PaneId) -> ContextMenu<AtlasCommand> {
        let common = self.common.get();
        let Some(pane) = self.pane(id) else { return dukui::menu::Menu::untitled(|_| {}) };
        let chosen = pane.chosen_items();
        if chosen.is_empty() {
            return self.folder_menu(pane.list());
        }
        let goals = common.drives().goals();
        let mut openers = common.openers().of_menu(chosen.iter().map(|item| item.kind));
        let folder = pane.path().unwrap_or("/");
        let paths = || chosen.iter().map(|item| (item.path(folder), item.is_folder()));
        keep_offered(&mut openers, paths, common.places().home());
        let around = Around { openers: &openers, ..self.around(&common, pane, &chosen, &goals) };
        self.context(&common, around.menu(), &pane.about())
    }

    /// The menu of the place that the list `list` shows, whatever is chosen
    /// there.
    pub(crate) fn folder_menu(&self, list: ListId) -> ContextMenu<AtlasCommand> {
        let common = self.common.get();
        let Some(pane) = self.pane_of(list) else {
            return dukui::menu::Menu::untitled(|_| {});
        };
        let around = self.around(&common, pane, &[], &[]);
        // What is chosen among the drives and the computers is no file.
        let around = match pane.place() {
            Where::Computer | Where::Network => {
                Around { drive: None, phone: None, place: None, computer: None, ..around }
            }
            _ => around,
        };
        self.context(&common, around.menu(), &About::Folder(list))
    }

    /// The menu of the files that were dropped with the other button.
    pub(crate) fn asking_menu(&self) -> ContextMenu<AtlasCommand> {
        let common = self.common.get();
        let Some(asking) = &self.asking else { return dukui::menu::Menu::untitled(|_| {}) };
        let menu = asking.menu(&self.around(&common, self.used(), &[], &[]));
        self.context(&common, menu, &About::Chosen)
    }

    /// The row `key` of the list `list`, while it is there.
    fn row(&self, list: ListId, key: &Name) -> Option<&Arc<Item>> {
        self.listed(list)?.get(key)
    }

    /// The groups of the list `list`, with how many rows each has.
    fn groups(&self, list: ListId) -> Vec<(Group, usize)> {
        let rows = self.listed(list).and_then(Listed::rows);
        rows.map_or_default(|rows| rows.groups().to_vec())
    }

    /// The keys of the rows of the list `list`.
    fn keys(&self, list: ListId) -> Keys<Name> {
        self.listed(list).map_or_default(Listed::keys)
    }

    /// How much of all that is in its folder `item` of the list `list`
    /// takes, while that is shown.
    fn part_of_whole(&self, list: ListId, item: &Item) -> Option<f64> {
        self.halves().iter().find(|pane| pane.list() == list)?.part_of_whole(item)
    }

    /// Whether `item` of the list `list`, a folder as it was, is in that
    /// folder no longer.
    fn is_gone_since(&self, list: ListId, item: &Item) -> bool {
        let pane = self.halves().iter().find(|pane| pane.list() == list);
        pane.and_then(Pane::moments).is_some_and(|moments| moments.is_gone(&item.key))
    }
}

/// How files are chosen: with a frame, and as the settings have it. Of two
/// folders side by side the bright edge shows which has the keyboard.
fn selecting(atlas: &Atlas) -> Selecting {
    let common = atlas.common.get();
    let selecting = Selecting::new().by_frame().by_header().one_press(common.one_press());
    let selecting = selecting.marked_by_app(atlas.halves().are_two());
    let selecting = selecting.leaves_escape(atlas.chooser.is_some()).leaves_space(true);
    match common.files().check_boxes {
        When::Fitting => selecting.check_boxes_for_fingers(),
        When::Always => selecting.check_boxes(true),
        When::Never => selecting,
    }
}

/// The command that says `said` in the list `list`.
fn says(list: ListId, said: OnList) -> AtlasCommand {
    AtlasCommand::List(list, said)
}

/// What a person can do with the files in every view. `$view` is a list, a
/// grid or a table of DukUI's whose keys are the names of `$list`'s rows:
/// each of the three is a type of its own, with the same methods.
macro_rules! rows {
    ($view:expr, $atlas:expr, $list:expr) => {{
        let id = $list.id();
        $view
            .selection(&$list.chosen, move |change| says(id, OnList::Select(change)))
            .selecting(super::selecting($atlas))
            .on_activate(move |key| says(id, OnList::Open(key)))
            .on_middle_press(move |key| Some(says(id, OnList::OpenBehind(key))))
            .row_name(move |atlas: &Atlas, key: &Name| cells::spoken(atlas, id, key))
            .row_state(move |atlas: &Atlas, key: &Name| cells::state(atlas, id, key))
            .edit_row_with(cells::renaming(id))
            .drag(move |atlas: &Atlas, keys: &Keys<Name>| parts::carried(atlas, id, keys))
            .drag_with_secondary()
            .drag_preview(move |atlas: &Atlas, keys: &Keys<Name>| {
                parts::drag_preview(atlas, id, keys)
            })
            .drop(&parts::files(), move |data| says(id, OnList::Dropped(data)))
            .accepts(move |atlas: &Atlas, offer: &DropOffer| {
                atlas.takes(&atlas.drop_target(id, &offer.place::<Name, Group>())?, offer)
            })
            .unordered_drops()
            .drop_words(move |atlas: &Atlas, offer: &DropOffer| {
                let target = atlas.drop_target(id, &offer.place::<Name, Group>());
                target
                    .and_then(|to| atlas.drop_words(&to, offer))
                    .unwrap_or_else(crate::words::none)
            })
            .spring_loaded(move |atlas: &Atlas, key: &Name| {
                atlas.row(id, key)?.is_folder().then(|| says(id, OnList::Open(key.clone())))
            })
            .on_zoom(move |steps| says(id, OnList::Zoomed(steps)))
            .empty_menu(move |atlas: &Atlas| atlas.folder_menu(id))
            .on_visible(move |seen| says(id, OnList::Seen(seen)))
            .anchor(::dukui::layout::Edge::Top)
    }};
}

/// The same for the files of the place that `$pane` is at, with what is said
/// when there are none.
macro_rules! files {
    ($view:expr, $atlas:expr, $pane:expr) => {
        crate::views::rows!($view, $atlas, $pane.own()).empty(parts::nothing_here($atlas, $pane))
    };
}

/// `$view` as an element, in the groups of `$list`'s folder if that has
/// some.
macro_rules! grouped {
    ($view:expr, $list:expr) => {{
        let (id, rows) = ($list.id(), $list.rows());
        if rows.is_none_or(|rows| rows.order().groups == file_kit::order::Groups::No) {
            $view.into_element()
        } else {
            $view
                .sections(
                    move |atlas: &Atlas| atlas.groups(id),
                    move |_: &Atlas, group: &Group| cells::heading(group.words()),
                )
                .collapsible()
                .into_element()
        }
    }};
}

use {files, grouped, rows};

#[cfg(test)]
mod tests;
