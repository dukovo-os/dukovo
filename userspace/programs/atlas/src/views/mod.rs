// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of a folder, in the view that it has.
//!
//! What a person can do with a file is the same in each view ([`files!`]);
//! a view says only where the files stand and what is written beside them.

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
use file_kit::names::Name;
use file_kit::order::Group;
use settings_file::files::{Files, Look, When};

use crate::commands::{About, AtlasCommand, Said};
use crate::menu::context;
use crate::pane::{Pane, PaneId};
use crate::window::Atlas;

/// The files of `pane`, as its view shows them.
pub fn shown(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let files = match pane.view().look {
        Look::ExtraLarge | Look::Large | Look::Medium | Look::Small => icons::icons(atlas, pane),
        Look::List => list::list(atlas, pane),
        Look::Details | Look::Columns => details::details(atlas, pane),
        Look::Tiles => tiles::tiles(atlas, pane),
        Look::Content => content::content(atlas, pane),
    };
    let id = pane.id();
    let files = files.id(pane.list()).context_menu(move |atlas: &Atlas| atlas.files_menu(id));
    if id == atlas.used().id() { files.initial_focus() } else { files }
}

impl Atlas {
    /// The menu of what is chosen in the pane `id`, or else of its folder.
    fn files_menu(&self, id: PaneId) -> ContextMenu<AtlasCommand> {
        let common = self.common.get();
        let Some(pane) = self.pane(id) else { return dukui::menu::Menu::untitled(|_| {}) };
        let chosen = pane.chosen_items();
        let goals = common.drives().goals();
        let around = self.around(&common, pane, &chosen, &goals);
        let menu = if chosen.is_empty() { around.empty_part() } else { around.menu() };
        context(&menu, &About::Chosen)
    }

    /// The row `key` of the pane `id`, while it is there.
    fn row(&self, id: PaneId, key: &Name) -> Option<&Arc<Item>> {
        self.pane(id)?.get(key)
    }

    /// The groups of the pane `id`, with how many rows each has.
    fn groups(&self, id: PaneId) -> Vec<(Group, usize)> {
        let rows = self.pane(id).and_then(Pane::rows);
        rows.map(|rows| rows.groups().to_vec()).unwrap_or_default()
    }

    /// The keys of the rows of the pane `id`.
    fn keys(&self, id: PaneId) -> Keys<Name> {
        self.pane(id).map(Pane::keys).unwrap_or_default()
    }
}

/// How files are chosen: with a frame, and as `settings` has it.
fn selecting(settings: &Files) -> Selecting {
    let selecting = Selecting::new().by_frame().by_header().one_press(settings.one_press);
    match settings.check_boxes {
        When::Fitting => selecting.check_boxes_for_fingers(),
        When::Always => selecting.check_boxes(true),
        When::Never => selecting,
    }
}

/// The command that says `said` of the pane `id`.
fn says(id: PaneId, said: Said) -> AtlasCommand {
    AtlasCommand::Pane(id, said)
}

/// What a person can do with the files in every view. `$view` is a list, a
/// grid or a table of DukUI's whose keys are the names of `$pane`'s rows:
/// each of the three is a type of its own, with the same methods.
macro_rules! files {
    ($view:expr, $atlas:expr, $pane:expr) => {{
        let (id, settings) = ($pane.id(), $atlas.common.get());
        let settings = settings.files();
        $view
            .selection(&$pane.chosen, move |change| says(id, Said::Select(change)))
            .selecting(super::selecting(settings))
            .on_activate(move |key| says(id, Said::Open(key)))
            .on_middle_press(move |key| Some(says(id, Said::OpenBehind(key))))
            .row_name(move |atlas: &Atlas, key: &Name| cells::spoken(atlas, id, key))
            .row_state(move |atlas: &Atlas, key: &Name| cells::state(atlas, id, key))
            .edit_row_with(cells::renaming(id))
            .drag(move |atlas: &Atlas, keys: &Keys<Name>| parts::carried(atlas, id, keys))
            .drag_preview(move |atlas: &Atlas, keys: &Keys<Name>| {
                parts::drag_preview(atlas, id, keys)
            })
            .drop(&[DataKind::Files], move |data| says(id, Said::Dropped(data)))
            .accepts(move |atlas: &Atlas, offer: &DropOffer| {
                atlas.takes(&atlas.drop_target(id, &offer.place::<Name, Group>())?, offer)
            })
            .drop_words(move |atlas: &Atlas, offer: &DropOffer| {
                let target = atlas.drop_target(id, &offer.place::<Name, Group>());
                target
                    .and_then(|to| atlas.drop_words(&to, offer))
                    .unwrap_or_else(crate::words::none)
            })
            .spring_loaded(move |atlas: &Atlas, key: &Name| {
                atlas.row(id, key)?.is_folder().then(|| says(id, Said::Open(key.clone())))
            })
            .on_zoom(move |steps| says(id, Said::Zoomed(steps)))
            .on_visible(move |seen| says(id, Said::Seen(seen)))
            .empty(parts::nothing_here($atlas, $pane))
    }};
}

/// `$view` as an element, in the groups of its folder if that has some.
macro_rules! grouped {
    ($view:expr, $pane:expr) => {{
        let id = $pane.id();
        if $pane.view().order.groups == file_kit::order::Groups::No {
            $view.into_element()
        } else {
            $view
                .sections(
                    move |atlas: &Atlas| atlas.groups(id),
                    move |_: &Atlas, group: &Group| cells::group(group),
                )
                .collapsible()
                .into_element()
        }
    }};
}

use {files, grouped};
