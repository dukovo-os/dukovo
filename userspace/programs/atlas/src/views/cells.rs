// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What every view shows of a file in the same way: its icon with the marks
//! on it, its name, how it stands while something is done to it, and the
//! field for another name.

use dukui::layout::Anchor;
use dukui::prelude::*;
use dukui::{RowEdit, RowState, icon, row_edit};
use file_kit::list::{Item, What};
use file_kit::names::{self, Name};
use file_kit::order::Group;
use file_kit::{kinds, marks};
use file_work::names::stem_and_ending;

use super::says;
use crate::apps::Installed;
use crate::commands::{AtlasCommand, Said};
use crate::common::Common;
use crate::look::{Inset, app_icon, sized};
use crate::pane::PaneId;
use crate::window::Atlas;
use crate::words;

/// The icon of `item` in the pane `id`, `points` large, with its marks at
/// the foot: the one that matters most at its start, a second one at its
/// end.
pub fn icon_of(atlas: &Atlas, id: PaneId, item: &Item, points: f64) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    if let Some(app) = atlas.app(&common, id, item) {
        return app_icon(app.icon.as_ref(), points);
    }
    // A mark can be read on the smallest icon, and stays a small part of a
    // large one.
    let size = (points / 3.0).clamp(9.0, 32.0);
    let corners = [Anchor::BottomStart, Anchor::BottomEnd];
    let picture = sized(icon::decorative(kinds::icon(item)), points);
    marks::of(item).zip(corners).fold(picture, |picture, (mark, corner)| {
        picture.overlay(sized(icon::decorative(mark.icon()), size), corner)
    })
}

/// The name of `item` in the pane `id` as the settings show it, or what
/// people call the app that it is.
pub fn name_of(atlas: &Atlas, id: PaneId, item: &Item) -> Text {
    let common = atlas.common.get();
    match atlas.app(&common, id, item) {
        Some(app) => Text::data(&app.name),
        None => Text::data(&names::in_row(item, common.files().endings)),
    }
}

/// The kind of `item` in the pane `id`.
pub fn kind_of(atlas: &Atlas, id: PaneId, item: &Item) -> Text {
    let common = atlas.common.get();
    match atlas.app(&common, id, item) {
        Some(_) => t!("atlas-kind-app"),
        None => words::kind(item, &common),
    }
}

/// What a reader says of the row `key`, and what typing finds it by: its
/// whole name.
pub fn spoken(atlas: &Atlas, id: PaneId, key: &Name) -> Text {
    let Some(item) = atlas.row(id, key) else { return words::none() };
    match atlas.app(&atlas.common.get(), id, item) {
        Some(app) => Text::data(&app.name),
        None => Text::data(&names::shown(&item.name)),
    }
}

/// How the row `key` stands: dimmed while it is cut or hidden, and with what
/// is done to it while it is deleted.
pub fn state(atlas: &Atlas, id: PaneId, key: &Name) -> RowState<AtlasCommand> {
    let Some((pane, item)) = atlas.pane(id).and_then(|pane| Some((pane, pane.get(key)?))) else {
        return RowState::plain();
    };
    if let Some(rows) = pane.rows().filter(|rows| rows.is_deleting(key)) {
        let busy = RowState::busy(t!("atlas-deleting"));
        return match rows.deleted_by(key) {
            Some(job) => busy.button(t!("atlas-stop"), AtlasCommand::StopWork(job)),
            None => busy,
        };
    }
    let folder = pane.path().unwrap_or("/");
    if item.hidden || atlas.common.get().is_cut(&item.path(folder)) {
        RowState::faint()
    } else {
        RowState::plain()
    }
}

/// The field for another name, in the row itself.
pub fn renaming(id: PaneId) -> RowEdit<Atlas, Name, AtlasCommand> {
    // The whole name, with an ending that the row may leave out: it is a
    // part of what is changed.
    let name_of = move |atlas: &Atlas, key: &Name| {
        atlas.row(id, key).map(|item| Text::data(&item.name)).unwrap_or_else(words::none)
    };
    row_edit(name_of, move |key, name| says(id, Said::Renamed(key, name)))
        .selects(move |atlas: &Atlas, key: &Name, name: &str| atlas.name_selected(id, key, name))
        .check(move |atlas: &Atlas, key: &Name, name: &str| atlas.wrong_name(id, key, name))
        .tab_goes_on()
        .slow_press(false)
        .one_only()
        .on_cancel(move |key| Some(says(id, Said::KeptName(key))))
}

impl Atlas {
    /// The installed app that the row `item` of the pane `id` is, if it is
    /// one.
    fn app<'a>(&self, common: &'a Common, id: PaneId, item: &Item) -> Option<&'a Installed> {
        common.apps().get(self.pane(id)?.path()?, &item.name)
    }

    /// How much of `name`, that of the row `key` in the pane `id`, is marked
    /// to be typed over, in bytes: a file's before its ending, and a
    /// folder's whole.
    fn name_selected(&self, id: PaneId, key: &Name, name: &str) -> usize {
        match self.row(id, key) {
            Some(item) if item.is_folder() => name.len(),
            _ => stem_and_ending(name).0.len(),
        }
    }

    /// What is wrong with `name` for the row `key` of the pane `id`.
    fn wrong_name(&self, id: PaneId, key: &Name, name: &str) -> Option<Text> {
        let pane = self.pane(id)?;
        let item = pane.get(key)?;
        let other = pane.get(name).filter(|other| other.key != *key);
        let rules = crate::names::rules(pane.path()?, &self.common.get());
        crate::names::wrong(name, rules).or_else(|| {
            other.map(|other| match (&item.what, &other.what) {
                (_, What::Folder) => t!("atlas-name-folder-there"),
                _ => t!("atlas-name-there"),
            })
        })
    }
}

/// The heading of the group `group`.
pub fn group(group: &Group) -> Element<AtlasCommand> {
    let words = text(group.words()).category().single_line();
    Inset { top: 7.0, end: 14.0, bottom: 3.0, start: 14.0 }.around(words)
}
