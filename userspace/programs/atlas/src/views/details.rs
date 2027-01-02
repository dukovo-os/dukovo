// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Details: a row for each file, with columns that can be sorted by, moved,
//! made wider and taken away.

use dukui::prelude::*;
use file_kit::names::Name;
use file_kit::order::{Column, Group};
use file_kit::places::Where;

use super::{cells, columns, files, grouped, says};
use crate::commands::{AtlasCommand, OnList};
use crate::listed::ListId;
use crate::pane::Pane;
use crate::parts;
use crate::window::Atlas;
use crate::words;

/// The least width of the column of folders where it shares the room.
const FOLDER: f64 = 128.0;

/// How large the icon of a row is, in points.
const ICON: f64 = 18.0;
/// The least height of a row.
const ROW: f64 = 24.0;
/// The least a name has before the other columns leave.
const NAME: f64 = 320.0;
/// The same among the recent files, whose folder and moment are what tells
/// one from another.
const RECENT: f64 = 140.0;
/// The same with two folders side by side, each half as wide, and in the
/// small window of the chooser.
const BESIDE: f64 = 170.0;
/// The bar that shows a row's part of the whole.
const BAR: (f64, f64) = (56.0, 6.0);

/// The rows of `pane` as a table.
pub fn details(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let id = pane.list();
    let layout = columns::layout(pane.view(), pane.place(), &atlas.kept.get());
    let columns = columns::offered(pane.place()).iter().enumerate();
    let is_small = atlas.halves().are_two() || atlas.chooser.is_some();
    let least = match pane.place() {
        Where::Recent => RECENT,
        _ if is_small => BESIDE,
        _ => NAME,
    };
    let columns = columns.map(|(at, &column)| {
        let label = columns::label(column, pane.place());
        let width = columns::width(column, pane.place(), pane.view().order.groups);
        described(id, column, label, at, least).width(width)
    });
    let table = table(move |atlas: &Atlas| atlas.keys(id), columns)
        .sort(pane.view().order.sorts(), move |sorts| says(id, OnList::Sorted(sorts)))
        .single_sort()
        .columns(&layout, move |layout| says(id, OnList::Columns(layout)))
        .column_menu()
        .quiet_header();
    let table = files!(table, atlas, pane).inset(Gap::from(4.0));
    grouped!(table, pane.own())
}

/// The column `column` under the header `label`, which leaves the table when the name would have
/// less than `least` beside it: the kind first, as the icon says it too,
/// then the others, the later one stands among all, `at`, the earlier.
fn described(
    id: ListId,
    column: Column,
    label: Text,
    at: usize,
    least: f64,
) -> dukui::TableColumn<Atlas, Name> {
    let described = table_column(label, move |atlas: &Atlas, key: &Name| {
        cell(atlas, id, key, column).unwrap_or_else(Element::empty)
    });
    let described = described.id(column).sort_key(column);
    let turn = if column == Column::Kind { 1 } else { 20 - at as u32 };
    match column {
        Column::Name => described.required().least_width(least),
        // Where it shares the room, a short word's worth holds it in a
        // narrow table.
        Column::Folder => described.least_width(FOLDER).leaves(turn),
        Column::Size => described.cell_align(Align::End).leaves(turn),
        _ => described.leaves(turn),
    }
}

fn cell(atlas: &Atlas, id: ListId, key: &Name, column: Column) -> Option<Element<AtlasCommand>> {
    let item = atlas.row(id, key)?;
    if column == Column::Name {
        let name = text(cells::name_of(atlas, id, item)).single_line();
        return Some(
            row![
                cells::icon_of(atlas, id, item, ICON),
                name.shrink_priority(1),
                cells::gone_since(atlas, id, item),
                cells::branch(atlas, id, item)
            ]
            .spacing(7.0)
            .align(Align::Center)
            .min_height(ROW)
            .tooltip(cells::tip(atlas, id, item)),
        );
    }
    let common = atlas.common.get();
    let said = match column {
        Column::Kind => Some(cells::kind_of(atlas, id, item)),
        Column::Opened => cells::opened_of(atlas, id, item),
        _ => words::cell(item, column, &common, atlas.now),
    };
    // A folder whose files are still counted has a dash.
    let said =
        said.or_else(|| (column == Column::Size && item.is_folder()).then(|| t!("atlas-dash")));
    let words = text(said?).caption().single_line();
    match atlas.part_of_whole(id, item).filter(|_| column == Column::Size) {
        Some(part) => Some(with_bar(words, part)),
        None => Some(words.into_element()),
    }
}

/// The size of a row with a bar for its part of all of them.
fn with_bar(words: impl IntoElement<AtlasCommand>, part: f64) -> Element<AtlasCommand> {
    let bar = meter(part, 0.0..=1.0).width(Length::Fixed(BAR.0)).height(Length::Fixed(BAR.1));
    row![bar, words.into_element()].spacing(Space::Related).align(Align::Center)
}
