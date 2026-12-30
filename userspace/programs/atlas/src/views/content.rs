// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Content: a wide row for each file, with what is known of it.

use dukui::Mark;
use dukui::prelude::*;
use file_kit::list::{Found, Item};
use file_kit::names::{self, Name};
use file_kit::order::{Column, Group};
use file_kit::places::Where;
use file_kit::search::Search;
use finding::hits::hits;

use super::{cells, files, grouped, says};
use crate::commands::{AtlasCommand, OnList};
use crate::inside;
use crate::listed::ListId;
use crate::pane::Pane;
use crate::parts;
use crate::window::Atlas;
use crate::words;

/// The rows of `pane`, wide, with a line between them.
pub fn content(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let id = pane.list();
    let size = f64::from(pane.view().icon_points());
    let row = move |atlas: &Atlas, key: &Name| wide(atlas, id, key, size);
    let list = list(move |atlas: &Atlas| atlas.keys(id), row).ruled();
    let list = files!(list, atlas, pane).inset(Gap::from(4.0));
    grouped!(list, pane.own())
}

/// The name of `item` with the folder it was found in beside it, and under it
/// the line with the words in it, or what it is. What was looked for is
/// marked.
fn found(
    atlas: &Atlas,
    id: ListId,
    item: &Item,
    (search, at): (&Search, &Found),
) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let name = match cells::called(atlas, &common, id, item) {
        Some(called) => text(called),
        None => {
            let shown = names::in_row(item, common.files().endings);
            let hits = hits(&shown, &search.question());
            text(Text::data(&shown)).marked(hits, Mark::Highlight)
        }
    };
    let place = words::cell(item, Column::Folder, &common, atlas.now).unwrap_or_else(words::none);
    let name = row![name.single_line(), text(place).caption().single_line().shrink_priority(1)];
    let below = match &at.line {
        Some(line) => {
            let hits = line.hits.iter().map(|hit| hit.start as usize..hit.end as usize);
            text(Text::data(&line.text)).marked(hits, Mark::Highlight)
        }
        None => text(match words::cell(item, Column::Size, &common, atlas.now) {
            Some(size) => {
                t!("atlas-tip-size", what = cells::kind_of(atlas, id, item), size = size)
            }
            None => cells::kind_of(atlas, id, item),
        }),
    };
    col![name.spacing(Space::Label).align(Align::Baseline), below.caption().single_line()]
}

fn wide(atlas: &Atlas, id: ListId, key: &Name, size: f64) -> Element<AtlasCommand> {
    let Some(item) = atlas.row(id, key) else { return Element::empty() };
    let common = atlas.common.get();
    let fact = |column| {
        let words = words::cell(item, column, &common, atlas.now).unwrap_or_else(words::none);
        text(words).caption().single_line()
    };
    let search = atlas.listed(id).and_then(|listed| match listed.place() {
        Where::Search(search) => Some(search),
        _ => None,
    });
    let start = match (search, &item.found) {
        (Some(search), Some(at)) => found(atlas, id, item, (search, at)),
        _ => {
            let pictured = atlas.pictured.get();
            let folder = atlas.listed(id).and_then(|listed| listed.folder_of(item));
            let about = folder.and_then(|folder| pictured.about(&item.path(folder)));
            let says = about.and_then(inside::line);
            col![
                text(cells::name_of(atlas, id, item)).single_line(),
                text(says.unwrap_or_else(|| cells::kind_of(atlas, id, item)))
                    .caption()
                    .single_line(),
            ]
        }
    };
    let when = if item.trashed.is_some() { Column::Deleted } else { Column::Changed };
    let how_large = search.is_none().then(|| fact(Column::Size));
    let end = col![fact(when), how_large].align(Align::End);
    let line = row![
        cells::icon_of(atlas, id, item, size),
        start.spacing(0.0).width(Length::Fill).shrink_priority(1),
        end.spacing(0.0),
    ];
    let line =
        line.spacing(12.0).align(Align::Center).padding(Inset::vertical(4.0).horizontal(8.0));
    line.tooltip(cells::tip(atlas, id, item))
}
