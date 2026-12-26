// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Content: a wide row for each file, with what is known of it.

use dukui::prelude::*;
use file_kit::names::Name;
use file_kit::order::{Column, Group};

use super::{cells, files, grouped, says};
use crate::commands::{AtlasCommand, OnList};
use crate::listed::ListId;
use crate::look::Inset;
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

fn wide(atlas: &Atlas, id: ListId, key: &Name, size: f64) -> Element<AtlasCommand> {
    let Some(item) = atlas.row(id, key) else { return Element::empty() };
    let common = atlas.common.get();
    let fact = |column| {
        let words = words::cell(item, column, &common, atlas.now).unwrap_or_else(words::none);
        text(words).caption().single_line()
    };
    let start = col![
        text(cells::name_of(atlas, id, item)).single_line(),
        text(cells::kind_of(atlas, id, item)).caption().single_line(),
    ];
    let when = if item.trashed.is_some() { Column::Deleted } else { Column::Changed };
    let end = col![fact(when), fact(Column::Size)].align(Align::End);
    let line = row![
        cells::icon_of(atlas, id, item, size),
        start.spacing(0.0).width(Length::Fill).shrink_priority(1),
        end.spacing(0.0),
    ];
    let line = Inset::of(4.0, 8.0).around(line.spacing(12.0).align(Align::Center));
    line.tooltip(cells::tip(atlas, id, item))
}
