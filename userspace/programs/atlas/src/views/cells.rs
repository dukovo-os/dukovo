// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What every view shows of a file in the same way: its icon with the marks
//! on it, its name, how it stands while something is done to it, and the
//! field for another name.

use dukui::format;
use dukui::prelude::*;
use dukui::style::Token;
use dukui::{RowEdit, RowState, Weight, icon, row_edit};
use file_kit::kinds::Class;
use file_kit::list::{Item, What};
use file_kit::marks::Mark;
use file_kit::names::{self, Name};
use file_kit::naming;
use file_kit::order::{Column, Groups};
use file_kit::places::{Place, Where};
use file_kit::{kinds, marks, pictures};
use file_work::names::stem_and_ending;

use super::says;
use crate::apps::Installed;
use crate::commands::{AtlasCommand, OnList};
use crate::common::Common;
use crate::listed::ListId;
use crate::look::{Tone, app_icon, sized, spoken_tag, tag};
use crate::window::Atlas;
use crate::words;

/// The icon of `item` in the list `list`, `points` large, with its marks.
pub fn icon_of(atlas: &Atlas, list: ListId, item: &Item, points: f64) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    if let Some(app) = atlas.app(&common, list, item) {
        return app_icon(app.icon.as_ref(), points);
    }
    let place = place_of(atlas, &common, list, item);
    let pictured = atlas.pictured.get();
    let folder = atlas.listed(list).and_then(|listed| listed.folder_of(item));
    let own = folder.and_then(|folder| pictured.get(&item.path(folder)));
    let icon = icon::decorative(place.map_or_else(|| kinds::icon(item), Place::icon));
    let picture = pictures::icon_of(item, sized(icon, points), own, points);
    // The reader hears the marks among the words of the row.
    marks::laid_on(picture, points, marks_of(atlas, &common, list, item))
}

/// The marks of `item` in the list `list`.
fn marks_of(
    atlas: &Atlas,
    common: &Common,
    list: ListId,
    item: &Item,
) -> impl Iterator<Item = Mark> + use<> {
    let folder = atlas.listed(list).and_then(|listed| listed.folder_of(item));
    let served =
        folder.is_some_and(|folder| common.household().serves(item.inode(), || item.path(folder)));
    marks::of(item, served)
}

/// The place that `item` in the list `list` is, if it is one: a folder that
/// each home has, or one at the top of the main disk.
fn place_of(atlas: &Atlas, common: &Common, list: ListId, item: &Item) -> Option<Place> {
    if item.kind.class() != Class::Folder {
        return None;
    }
    let listed = atlas.listed(list)?;
    match listed.place() {
        // It is called as it is now.
        Where::Earlier(was) => common.places().place_in(&was.now(), &item.name),
        _ => common.places().place_in(listed.folder_of(item)?, &item.name),
    }
}

/// What people call `item` in the list `list`, if that is not its name: the
/// words of a place, or of the app that it is.
pub(super) fn called(atlas: &Atlas, common: &Common, list: ListId, item: &Item) -> Option<Text> {
    let app = atlas.app(common, list, item).map(|app| Text::data(&app.name));
    app.or_else(|| place_of(atlas, common, list, item).map(Place::words))
}

/// The word beside the name of `item` that it is in the folder no longer,
/// where that shows as it was.
pub fn gone_since(atlas: &Atlas, list: ListId, item: &Item) -> Option<Element<AtlasCommand>> {
    atlas.is_gone_since(list, item).then(|| tag(Tone::Past, t!("atlas-earlier-gone")))
}

/// The branch that `item` of the list `list` is at, a small word beside its
/// name.
pub fn branch(atlas: &Atlas, list: ListId, item: &Item) -> Option<Element<AtlasCommand>> {
    let branch = atlas.branch_of(list, item)?;
    Some(spoken_tag(Tone::Quiet, branch.short(), branch.spoken()))
}

/// The name of `item` in the list `list` as the settings show it, or what
/// people call it.
pub fn name_of(atlas: &Atlas, list: ListId, item: &Item) -> Text {
    let common = atlas.common.get();
    let called = called(atlas, &common, list, item);
    called.unwrap_or_else(|| Text::data(&names::in_row(item, common.files().endings)))
}

/// The kind of `item` in the list `list`, or what it is for if it is one of
/// the folders at the top of the main disk.
pub fn kind_of(atlas: &Atlas, list: ListId, item: &Item) -> Text {
    let common = atlas.common.get();
    if atlas.app(&common, list, item).is_some() {
        return t!("atlas-kind-app");
    }
    let place = place_of(atlas, &common, list, item);
    place.and_then(Place::line).unwrap_or_else(|| words::kind(item, &common))
}

/// When `item` in the list `list` was opened last: under a heading that says
/// the day the time alone, and under one that says the month the day alone.
pub fn opened_of(atlas: &Atlas, list: ListId, item: &Item) -> Option<Text> {
    let at = names::instant(*item.opened.as_deref()?);
    let days = at.date().days_until(atlas.now.date());
    let order = atlas.listed(list)?.rows()?.order();
    Some(match days {
        _ if order.groups != Groups::Day => format::when(at, atlas.now),
        0..7 => dukui::format::time(at.time()),
        _ => dukui::format::long_month_day(at.date()),
    })
}

/// The tip of `item` in the list `list`: its whole name, what it is and what
/// its marks mean.
pub fn tip(atlas: &Atlas, list: ListId, item: &Item) -> Text {
    let common = atlas.common.get();
    let what = match words::cell(item, Column::Size, &common, atlas.now) {
        Some(size) => t!("atlas-tip-size", what = kind_of(atlas, list, item), size = size),
        None => kind_of(atlas, list, item),
    };
    let when = words::cell(item, Column::Changed, &common, atlas.now);
    let when = when.map(|when| t!("atlas-tip-changed", when = when));
    let gone = atlas.is_gone_since(list, item).then(|| t!("atlas-earlier-gone-since"));
    let branch = atlas.branch_of(list, item);
    let branch = branch.map(|branch| t!("atlas-tip-branch", branch = branch.words()));
    let lines = [what]
        .into_iter()
        .chain(when)
        .chain(branch)
        .chain(gone)
        .chain(marks_of(atlas, &common, list, item).map(Mark::words));
    lines.fold(whole_name(atlas, &common, list, item), |above, below| {
        t!("atlas-tip", above = above, below = below)
    })
}

/// What a reader says of the row `key`, and what typing finds it by: its
/// whole name.
pub fn spoken(atlas: &Atlas, list: ListId, key: &Name) -> Text {
    let Some(item) = atlas.row(list, key) else { return words::none() };
    whole_name(atlas, &atlas.common.get(), list, item)
}

/// The same with the branch that the row is at, if it is at one.
pub fn spoken_with_branch(atlas: &Atlas, list: ListId, key: &Name) -> Text {
    let name = spoken(atlas, list, key);
    match atlas.row(list, key).and_then(|item| atlas.branch_of(list, item)) {
        Some(branch) => t!("atlas-name-and-branch", name = name, branch = branch.spoken()),
        None => name,
    }
}

/// What people call `item` in the list `list`, else its whole name.
fn whole_name(atlas: &Atlas, common: &Common, list: ListId, item: &Item) -> Text {
    let called = called(atlas, common, list, item);
    called.unwrap_or_else(|| Text::data(&format::file_name(&item.name)))
}

/// How the row `key` stands: dimmed while it is cut or hidden, and with what
/// is done to it while it is deleted.
pub fn state(atlas: &Atlas, list: ListId, key: &Name) -> RowState<AtlasCommand> {
    let listed = atlas.listed(list);
    let Some((listed, item)) = listed.and_then(|listed| Some((listed, listed.get(key)?))) else {
        return RowState::plain();
    };
    if let Some(rows) = listed.rows().filter(|rows| rows.is_deleting(key)) {
        let busy = RowState::busy(t!("atlas-deleting"));
        return match rows.deleted_by(key) {
            Some(job) => busy.button(t!("atlas-stop"), AtlasCommand::StopWork(job)),
            None => busy,
        };
    }
    let folder = listed.path().unwrap_or("/");
    if item.hidden || atlas.common.get().is_cut(&item.path(folder)) {
        RowState::faint()
    } else {
        RowState::plain()
    }
}

/// The field for another name, in the row itself.
pub fn renaming(list: ListId) -> RowEdit<Atlas, Name, AtlasCommand> {
    // The whole name, with an ending that the row may leave out: it is a
    // part of what is changed.
    let name_of = move |atlas: &Atlas, key: &Name| {
        atlas.row(list, key).map_or_else(words::none, |item| Text::data(&item.name))
    };
    row_edit(name_of, move |key, name| says(list, OnList::Renamed(key, name)))
        .selects(move |atlas: &Atlas, key: &Name, name: &str| atlas.name_selected(list, key, name))
        .check(move |atlas: &Atlas, key: &Name, name: &str| atlas.wrong_name(list, key, name))
        .tab_goes_on()
        .slow_press(false)
        .by_window()
        .on_cancel(move |key| Some(says(list, OnList::KeptName(key))))
}

impl Atlas {
    /// The installed app that the row `item` of the list `list` is, if it is
    /// one.
    pub(crate) fn app<'a>(
        &self,
        common: &'a Common,
        list: ListId,
        item: &Item,
    ) -> Option<&'a Installed> {
        common.apps().get(self.listed(list)?.folder_of(item)?, &item.name)
    }

    /// How much of `name`, that of the row `key` in the list `list`, is marked
    /// to be typed over, in bytes: a file's before its ending, and a
    /// folder's whole.
    fn name_selected(&self, list: ListId, key: &Name, name: &str) -> usize {
        match self.row(list, key) {
            Some(item) if item.is_folder() => name.len(),
            _ => stem_and_ending(name).0.len(),
        }
    }

    /// What is wrong with `name` for the row `key` of the list `list`.
    fn wrong_name(&self, list: ListId, key: &Name, name: &str) -> Option<Text> {
        let listed = self.listed(list)?;
        let folder = listed.folder_of(listed.get(key)?)?;
        // What was found is known by its path.
        let taken = match listed.place() {
            at if at.gathers() => listed.get(&file_work::join(folder, name)),
            _ => listed.get(name),
        };
        let other = taken.filter(|other| other.key != *key);
        let rules = self.common.get().names_at(folder);
        naming::wrong(name, rules)
            .or_else(|| other.map(|other| naming::is_there(other.what == What::Folder)))
    }
}

/// The heading `words` of a group of files or drives, which the list draws
/// with an arrow and a line.
pub fn heading(words: Text) -> Element<AtlasCommand> {
    let words =
        text(words).style(TextStyle::body().weight(Weight::Semibold)).color(Token::Instruction);
    words.padding(Inset::vertical(7.0).bottom(3.0))
}
