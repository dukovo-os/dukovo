// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! List: small icons with their names, which fill a column down and go on in
//! the next one.

use dukui::layout::Edge;
use dukui::prelude::*;
use file_kit::names::Name;
use file_kit::order::Group;

use super::{cells, files, grouped, says};
use crate::commands::{AtlasCommand, OnList};
use crate::listed::ListId;
use crate::pane::Pane;
use crate::parts;
use crate::window::Atlas;

/// How large an icon is, in points, and how wide a column.
const ICON: f64 = 16.0;
const COLUMN: f64 = 180.0;

/// The rows of `pane` in columns that are read downward.
pub fn list(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let id = pane.list();
    let cells = move |atlas: &Atlas, key: &Name| cell(atlas, id, key);
    let grid = grid_list(move |atlas: &Atlas| atlas.keys(id), cells)
        .columns(GridColumns::Fill(COLUMN))
        .flow(GridFlow::Down);
    let grid = files!(grid, atlas, pane)
        // A cell is read by its name alone, unlike a row of Details.
        .row_name(move |atlas: &Atlas, key: &Name| cells::spoken_with_branch(atlas, id, key))
        .anchor(Edge::Start)
        .inset(Space::Related);
    grouped!(grid, pane.own())
}

fn cell(atlas: &Atlas, id: ListId, key: &Name) -> Element<AtlasCommand> {
    let Some(item) = atlas.row(id, key) else { return Element::empty() };
    let name = text(cells::name_of(atlas, id, item)).single_line();
    let name = name.shrink_priority(1);
    let line = row![cells::icon_of(atlas, id, item, ICON), name, cells::branch(atlas, id, item)];
    let line = line.spacing(6.0).align(Align::Center);
    line.padding(Inset::vertical(2.0).horizontal(6.0)).tooltip(cells::tip(atlas, id, item))
}
