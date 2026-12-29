// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tiles: an icon with the name, the kind and the size beside it.

use dukui::prelude::*;
use file_kit::names::Name;
use file_kit::order::{Column, Group};

use super::{cells, files, grouped, says};
use crate::commands::{AtlasCommand, OnList};
use crate::listed::ListId;
use crate::pane::Pane;
use crate::parts;
use crate::window::Atlas;
use crate::words;

/// How wide a tile is at the least, in points.
const TILE: f64 = 200.0;

/// The rows of `pane` as tiles.
pub fn tiles(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let id = pane.list();
    let size = f64::from(pane.view().icon_points());
    let cells = move |atlas: &Atlas, key: &Name| cell(atlas, id, key, size);
    let grid = grid_list(move |atlas: &Atlas| atlas.keys(id), cells)
        .columns(GridColumns::Fill(TILE))
        .gap(Space::Tight);
    let grid = files!(grid, atlas, pane).inset(Space::Related);
    grouped!(grid, pane.own())
}

fn cell(atlas: &Atlas, id: ListId, key: &Name, size: f64) -> Element<AtlasCommand> {
    let Some(item) = atlas.row(id, key) else { return Element::empty() };
    let common = atlas.common.get();
    let its_size = words::cell(item, Column::Size, &common, atlas.now);
    let lines = col![
        text(cells::name_of(atlas, id, item)).single_line(),
        text(cells::kind_of(atlas, id, item)).caption().single_line(),
        its_size.map(|words| text(words).caption().single_line()),
    ];
    let tile = row![cells::icon_of(atlas, id, item, size), lines.spacing(0.0)];
    let tile =
        tile.spacing(10.0).align(Align::Center).padding(Inset::vertical(4.0).horizontal(8.0));
    tile.tooltip(cells::tip(atlas, id, item))
}
