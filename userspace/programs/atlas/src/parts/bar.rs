// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The command bar: what can be done here now, and nothing else. Its lines
//! are file-kit's, with the row of pictures for what is done most.

use dukui::menu;
use dukui::prelude::*;
use file_kit::menus::{Does, Line, Part};
use file_kit::places::Where;

use super::address::{choices, first_places};
use crate::bring_in::{PhotosCommand, Size};
use crate::commands::{About, AtlasCommand};
use crate::menu::{entry, put};
use crate::sidebar::favorite_words;
use crate::window::Atlas;

/// The pictures behind the words.
const PICTURES: [Does; 5] = [Does::Cut, Does::Copy, Does::Paste, Does::Rename, Does::Trash];

/// The command bar for what is chosen. With no room for the sidebar it has
/// a menu of the places.
pub fn bar(atlas: &Atlas, sidebar_is_away: bool) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let pane = atlas.used();
    if pane.photos.is_some() {
        return photos(atlas, sidebar_is_away);
    }
    let chosen = pane.chosen_items();
    let around = atlas.around(&common, pane, &chosen, &[]);
    let about = About::Chosen;
    let places = sidebar_is_away.then(|| places(atlas).icon("sidebar-pane").icon_only());
    let lines: Vec<_> = around.bar().iter().map(|part| entry(&in_words(part), &about)).collect();
    let pictures = matches!(pane.place(), Where::Folder(_)).then_some(PICTURES);
    let pictures = pictures
        .into_iter()
        .flatten()
        .map(|does| entry(&Part::Line(around.line(does)), &about).icon_only());
    let pictures: Vec<_> = pictures.collect();
    let details = Line { icon: Some("details-pane"), ..around.line(Does::Details) };
    let rule = (!pictures.is_empty()).then(separator);
    command_bar![places, lines, rule, pictures]
        .at_end(views(&around).icon("view-list-details").icon_only())
        .at_end(entry(&Part::Line(details), &about).icon_only())
        .at_end(help(&around).icon("help-browser").icon_only())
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
    command_bar![places, Vec::from(choose)]
        .at_end(sizes.icon("view-grid").icon_only())
        .into_element()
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

/// The menu of views, with the slider for the sizes between them.
fn views(around: &file_kit::menus::Around<'_>) -> menu::Entry<AtlasCommand> {
    menu::submenu_of(t!("atlas-views"), |entries| {
        put(&around.views().parts, &About::Chosen, entries);
    })
}

/// What the sidebar would show: the favorites, and where one can begin.
fn places(atlas: &Atlas) -> menu::Entry<AtlasCommand> {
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
        entries.push(choices(pane, first_places(&common)));
    })
}

fn help(around: &file_kit::menus::Around<'_>) -> menu::Entry<AtlasCommand> {
    menu::submenu_of(t!("atlas-help"), |entries| {
        put(&around.help().parts, &About::Chosen, entries);
    })
}
