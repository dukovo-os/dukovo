// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Columns: one for each folder on the way, the folder itself, and beside
//! it what is chosen there: the files of a folder, or what a file is.

use std::sync::Arc;

use dukui::prelude::*;
use dukui::{BrowserColumn, TextAlign, TextStyle, Weight, browser_column, column_browser};
use file_kit::list::{Folder, Item, Phase};
use file_kit::names::Name;
use file_kit::order::{self, Group};
use file_kit::places::Where;

use super::{cells, grouped, named, rows, says};
use crate::commands::{AtlasCommand, OnList};
use crate::listed::{ListId, Listed};
use crate::look::{Inset, Sign, column, sign};
use crate::pane::Pane;
use crate::parts;
use crate::window::Atlas;
use crate::words;

/// How large the icon of a row is, in points, and that of a file which is
/// chosen.
const ICON: f64 = 16.0;
const LARGE: f64 = 96.0;
/// How wide a column is until the person makes it wider or narrower.
const WIDTH: f64 = 200.0;

/// The columns of `pane`.
pub fn browser(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let lists = pane.columns().map(|list| {
        let (name, _) = parts::name_at(list.place(), atlas.common.get().places());
        browser_column(Some(list.place().clone()), files(atlas, pane, list)).label(name)
    });
    let last = match &pane.chosen_items()[..] {
        [item] if pane.columns().last().is_some_and(|last| last.id() == pane.list()) => {
            about(atlas, pane.list(), item)
        }
        // The columns keep their width, whatever is chosen: the room that
        // they leave stays empty.
        _ => browser_column(None, Element::empty()).width(0.0).least_width(0.0),
    };
    column_browser(lists.map(|list| list.width(WIDTH)).chain([last])).into_element()
}

/// The files of `list`, or why there are none.
fn files(atlas: &Atlas, pane: &Pane, list: &Listed) -> Element<AtlasCommand> {
    let id = list.id();
    let Some(folder) = list.rows() else { return Element::empty() };
    let is_own = id == pane.list();
    let instead = if is_own { parts::instead(atlas, pane, folder) } else { None };
    let content = instead.unwrap_or_else(|| {
        let rows = dukui::list(
            move |atlas: &Atlas| atlas.keys(id),
            move |atlas: &Atlas, key: &Name| cell(atlas, id, key),
        );
        let rows = rows!(rows, atlas, list).inset(Gap::from(4.0)).empty(nothing(folder));
        named(atlas, pane, list, grouped!(rows, list))
    });
    let across = [false, true].map(|onward| says(id, OnList::Across(onward)));
    column(content, (!is_own).then(|| says(id, OnList::Turned)), across)
}

fn cell(atlas: &Atlas, id: ListId, key: &Name) -> Element<AtlasCommand> {
    let Some(item) = atlas.row(id, key) else { return Element::empty() };
    let name = text(cells::name_of(atlas, id, item)).single_line().width(Length::Fill);
    // An app is no folder to whoever looks at it.
    let goes_on = item.is_folder() && atlas.app(&atlas.common.get(), id, item).is_none();
    let line = row![
        cells::icon_of(atlas, id, item, ICON),
        name.shrink_priority(1),
        goes_on.then(|| sign(Sign::Beneath, 8.0, Token::Muted)),
    ];
    Inset::of(2.0, 6.0).around(line.spacing(6.0).align(Align::Center))
}

/// What stands in a column with no rows.
fn nothing(folder: &Folder) -> Element<AtlasCommand> {
    let words = match folder.phase() {
        // While nothing is known yet a word would only flash by.
        Phase::Reading => return Element::empty(),
        Phase::Waiting => t!("atlas-waiting"),
        Phase::Closed { .. } => t!("atlas-closed"),
        Phase::Ready if folder.hidden_count() > 0 && !folder.shows_hidden() => {
            t!("atlas-only-hidden")
        }
        Phase::Ready => t!("atlas-empty"),
        _ => t!("atlas-unreadable"),
    };
    let words = text(words).caption().text_align(TextAlign::Center).width(Length::Fill);
    Inset::of(12.0, 8.0).around(words)
}

/// What the chosen file `item` of the list `list` is.
fn about(
    atlas: &Atlas,
    list: ListId,
    item: &Arc<Item>,
) -> BrowserColumn<AtlasCommand, Option<Where>> {
    let common = atlas.common.get();
    let name = cells::name_of(atlas, list, item);
    let fact = |column| words::cell(item, column, &common, atlas.now);
    let kind = cells::kind_of(atlas, list, item);
    let kind = match fact(order::Column::Size) {
        Some(size) => t!("atlas-kind-size", kind = kind, size = size),
        None => kind,
    };
    let changed = fact(order::Column::Changed).map(|when| text(when).caption());
    let title = TextStyle::body().weight(Weight::Semibold);
    let about = col![
        row![cells::icon_of(atlas, list, item, LARGE)].center().width(Length::Fill),
        text(name.clone()).style(title).max_lines(3),
        text(kind).caption(),
        changed,
    ];
    let about = Inset::of(10.0, 10.0).around(about.spacing(Space::Tight));
    browser_column(None, about).label(name).width(WIDTH)
}
