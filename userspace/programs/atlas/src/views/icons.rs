// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The four sizes of icons, and every size between: the name under a large
//! one, and beside a small one.

use dukui::TextAlign;
use dukui::prelude::*;
use file_kit::names::Name;
use file_kit::order::Group;

use super::{cells, files, grouped, says};
use crate::commands::{AtlasCommand, OnList};
use crate::listed::ListId;
use crate::pane::Pane;
use crate::parts;
use crate::window::Atlas;

/// The largest icon, in points, that has its name beside it.
const BESIDE: u16 = 24;
/// How wide a cell with the name beside the icon is, over the icon.
const NAME: f64 = 150.0;
/// The least room for a name under its icon.
const UNDER: f64 = 88.0;

/// The rows of `pane` as icons.
pub fn icons(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let id = pane.list();
    let points = pane.view().icon_points();
    let size = f64::from(points);
    let cells = move |atlas: &Atlas, key: &Name| cell(atlas, id, key, size);
    let across = if points <= BESIDE {
        GridColumns::Fill(size + NAME)
    } else {
        GridColumns::Spread(UNDER.max(size + 16.0))
    };
    let grid =
        grid_list(move |atlas: &Atlas| atlas.keys(id), cells).columns(across).gap(Space::Tight);
    let grid = files!(grid, atlas, pane).inset(Space::Related);
    grouped!(grid, pane.own())
}

fn cell(atlas: &Atlas, id: ListId, key: &Name, size: f64) -> Element<AtlasCommand> {
    let Some(item) = atlas.row(id, key) else { return Element::empty() };
    let name = text(cells::name_of(atlas, id, item));
    let picture = cells::icon_of(atlas, id, item, size);
    if size <= f64::from(BESIDE) {
        let line = row![picture, name.single_line()].spacing(6.0).align(Align::Center);
        return line
            .padding(Inset::vertical(3.0).horizontal(6.0))
            .tooltip(cells::tip(atlas, id, item));
    }
    let name = name.style(TextStyle::caption()).max_lines(2).text_align(TextAlign::Center);
    let cell = col![picture, name].spacing(4.0).align(Align::Center);
    let cell = cell.padding(Inset::vertical(6.0).horizontal(2.0).bottom(5.0));
    cell.tooltip(cells::tip(atlas, id, item))
}
