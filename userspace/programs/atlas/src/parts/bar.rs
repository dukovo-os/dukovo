// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The command bar: what can be done here now, and nothing else. Its lines
//! are file-kit's, with the row of pictures for what is done most.

use dukui::menu;
use dukui::prelude::*;
use file_kit::menus::{Around, Does, Line, Part};
use file_kit::places::{self, Where};
use file_kit::views::POINTS;

use super::address::{choices, first_places};
use crate::bring_in::{PhotosCommand, Size};
use crate::commands::{About, AtlasCommand, Said};
use crate::menu::{entry, put};
use crate::pane::Pane;
use crate::sidebar::favorite_words;
use crate::window::Atlas;

/// The pictures behind the words.
const PICTURES: [Does; 5] = [Does::Cut, Does::Copy, Does::Paste, Does::Rename, Does::Trash];

/// The command bar for what is chosen. With no room for the sidebar it has
/// a menu of the places, and at its end a button for the pane that `side`
/// shows and hides, where there is room for one.
pub fn bar(atlas: &Atlas, sidebar_is_away: bool, side: Option<Does>) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let pane = atlas.used();
    if pane.photos.is_some() {
        return photos(atlas, sidebar_is_away);
    }
    let chosen = pane.chosen_items();
    let openers = common.openers().of_all(chosen.iter().map(|item| item.kind));
    let around = Around { openers: &openers, ..atlas.around(&common, pane, &chosen, &[]) };
    let about = About::Chosen;
    let places = sidebar_is_away.then(|| places(atlas).icon("sidebar-pane").icon_only());
    let lines: Vec<_> = around.bar().iter().map(|part| entry(&in_words(part), &about)).collect();
    let has_files = matches!(pane.place(), Where::Folder(_) | Where::Search(_));
    let pictures = has_files.then_some(PICTURES);
    // The shares on a computer's page can be copied from, and that is all.
    let is_computers = pane.path().is_some_and(|path| places::computer_of(path).is_some());
    let pictures = pictures
        .into_iter()
        .flatten()
        .filter(|does| !is_computers || *does == Does::Copy)
        .map(|does| entry(&Part::Line(around.line(does)), &about).icon_only());
    let pictures: Vec<_> = pictures.collect();
    // What is said of a search stands where the details would.
    let side = side.filter(|side| *side != Does::Details || pane.search().is_none());
    let side = side.map(|side| {
        let icon = if side == Does::Details { "details-pane" } else { "preview-pane" };
        let line = Line { icon: Some(icon), ..around.line(side) };
        entry(&Part::Line(line), &about).icon_only().keep_visible()
    });
    let rule = (!pictures.is_empty()).then(separator);
    // Little can be done in a folder as it was, and its band says what.
    let help =
        pane.was().is_none().then(|| help(&around).icon("help-browser").icon_only().keep_visible());
    command_bar![places, lines, rule, pictures]
        .end(views(&around, pane).icon("view-list-details").icon_only().keep_visible())
        .end(side)
        .end(help)
        .into_element()
}

/// The command bar of the page that brings in photos.
fn photos(atlas: &Atlas, sidebar_is_away: bool) -> Element<AtlasCommand> {
    let pane = atlas.used().id();
    let now = atlas.kept.get().photos.size;
    let does = |command| AtlasCommand::Photos(pane, command);
    let places = sidebar_is_away.then(|| places(atlas).icon("sidebar-pane").icon_only());
    let sizes = menu::submenu_of(t!("atlas-views"), |entries| {
        for size in Size::ALL.into_iter().rev() {
            entries.push(menu::radio_item(size == now, does(PhotosCommand::Sized(size))));
        }
    });
    let choose = [true, false].map(|all| item(does(PhotosCommand::ChooseAll(all))));
    command_bar![places, Vec::from(choose)].end(sizes.icon("view-grid").icon_only()).into_element()
}

/// `part` with no picture: the words come first in the bar, and pictures
/// alone behind them.
fn in_words(part: &Part) -> Part {
    let mut part = part.clone();
    match &mut part {
        Part::Line(Line { icon, .. }) | Part::More { icon, .. } => *icon = None,
        Part::Rule => {}
    }
    part
}

/// The menu of views.
fn views(around: &file_kit::menus::Around<'_>, pane: &Pane) -> menu::Entry<AtlasCommand> {
    let (id, points) = (pane.id(), pane.view().icon_points());
    menu::submenu_of(t!("atlas-views"), |entries| {
        put(&around.views().parts, &About::Chosen, entries);
        entries.push(separator());
        entries.push(menu::slider_item(points, POINTS, move |points| {
            AtlasCommand::Pane(id, Said::Sized(f64::from(points)))
        }));
    })
}

/// What the sidebar would show: the favorites, and where one can begin.
pub(crate) fn places(atlas: &Atlas) -> menu::Entry<AtlasCommand> {
    let common = atlas.common.get();
    let pane = atlas.used();
    let favorites = common.files().sidebar.favorites.iter().map(|one| {
        let to = Where::Folder(one.path.clone());
        (favorite_words(&one.path, &common), common.places().icon(&one.path), to)
    });
    let favorites: Vec<_> = favorites.collect();
    menu::submenu_of(t!("atlas-places-menu"), |entries| {
        entries.push(choices(pane, favorites));
        entries.push(separator());
        entries.push(choices(pane, first_places(atlas)));
    })
}

fn help(around: &file_kit::menus::Around<'_>) -> menu::Entry<AtlasCommand> {
    menu::submenu_of(t!("atlas-help"), |entries| {
        put(&around.help().parts, &About::Chosen, entries);
    })
}
