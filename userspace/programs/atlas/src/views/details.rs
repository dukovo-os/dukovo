// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Details: a row for each file, with columns that can be sorted by, moved,
//! made wider and taken away.

use dukui::prelude::*;
use file_kit::names::Name;
use file_kit::order::{Column, Group};

use super::{cells, columns, files, grouped, says};
use crate::commands::{AtlasCommand, Said};
use crate::pane::{Pane, PaneId};
use crate::parts;
use crate::window::Atlas;
use crate::words;

/// How large the icon of a row is, in points.
const ICON: f64 = 18.0;
/// The bar that shows a row's part of the whole.
const BAR: (f64, f64) = (56.0, 6.0);

/// The rows of `pane` as a table.
pub fn details(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let id = pane.id();
    let layout = columns::layout(pane.view(), pane.place(), &atlas.kept.get());
    let columns = columns::offered(pane.place()).iter().enumerate();
    let columns = columns.map(|(at, &column)| described(id, column, at));
    let table = table(move |atlas: &Atlas| atlas.keys(id), columns)
        .sort(pane.view().order.sorts(), move |sorts| says(id, Said::Sorted(sorts)))
        .single_sort()
        .columns(&layout, move |layout| says(id, Said::Columns(layout)))
        .column_menu();
    let table = files!(table, atlas, pane).inset(Gap::from(4.0));
    grouped!(table, pane)
}

/// The column `column`, which leaves the table when it has no room for it
/// the earlier the later it stands among all, `at`.
fn described(id: PaneId, column: Column, at: usize) -> dukui::TableColumn<Atlas, Name> {
    let described = table_column(words::label(column), move |atlas: &Atlas, key: &Name| {
        cell(atlas, id, key, column).unwrap_or_else(Element::empty)
    });
    let described = described.id(column).sort_key(column).width(columns::width(column));
    match column {
        Column::Name => described.required().least_width(140.0),
        Column::Size => described.cell_align(Align::End).leaves(10 - at as u32),
        _ => described.leaves(20 - at as u32),
    }
}

fn cell(atlas: &Atlas, id: PaneId, key: &Name, column: Column) -> Option<Element<AtlasCommand>> {
    let pane = atlas.pane(id)?;
    let item = pane.get(key)?;
    if column == Column::Name {
        let name = text(cells::name_of(atlas, id, item)).single_line();
        return Some(
            row![cells::icon_of(atlas, id, item, ICON), name].spacing(6.0).align(Align::Center),
        );
    }
    let common = atlas.common.get();
    let said = match column {
        Column::Kind => Some(cells::kind_of(atlas, id, item)),
        _ => words::cell(item, column, &common, atlas.now),
    };
    // A folder whose files are still counted has a dash.
    let said =
        said.or_else(|| (column == Column::Size && item.is_folder()).then(|| t!("atlas-dash")));
    let words = text(said?).caption().single_line();
    match pane.part_of_whole(item).filter(|_| column == Column::Size) {
        Some(part) => Some(with_bar(words, part)),
        None => Some(words.into_element()),
    }
}

/// The size of a row with a bar for its part of all of them.
fn with_bar(words: impl IntoElement<AtlasCommand>, part: f64) -> Element<AtlasCommand> {
    let bar = meter(part, 0.0..=1.0).width(Length::Fixed(BAR.0)).height(Length::Fixed(BAR.1));
    row![bar, words.into_element()].spacing(Space::Related).align(Align::Center)
}
