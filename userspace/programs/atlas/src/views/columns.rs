// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The columns of Details: which there are, how wide they are, and what a
//! change of the table's layout means for the view of the folder.
//!
//! A view keeps which columns show and in which order. How wide one is, is
//! the same in every folder.

use dukui::ColumnLayout;
use dukui::prelude::*;
use file_kit::order::{Column, Groups};
use file_kit::places::Where;
use file_kit::views::View;

use crate::kept::Kept;
use crate::words;

/// The columns of a folder.
const OF_FOLDER: [Column; 8] = [
    Column::Name,
    Column::Changed,
    Column::Kind,
    Column::Size,
    Column::Made,
    Column::Owner,
    Column::Rights,
    Column::Ending,
];

/// Those of the Trash.
const OF_TRASH: [Column; 6] =
    [Column::Name, Column::Deleted, Column::From, Column::Size, Column::Goes, Column::Kind];

/// Those of what was found.
const OF_SEARCH: [Column; 7] = [
    Column::Name,
    Column::Folder,
    Column::Changed,
    Column::Made,
    Column::Kind,
    Column::Size,
    Column::Owner,
];

/// Those of the recent files.
const OF_RECENT: [Column; 6] =
    [Column::Name, Column::Folder, Column::Opened, Column::Changed, Column::Kind, Column::Size];

/// The columns that the place `at` can show.
#[must_use]
pub fn offered(at: &Where) -> &'static [Column] {
    match at {
        Where::Trash => &OF_TRASH,
        Where::Search(_) => &OF_SEARCH,
        Where::Recent => &OF_RECENT,
        _ => &OF_FOLDER,
    }
}

/// The header of `column` at the place `at`.
#[must_use]
pub fn label(column: Column, at: &Where) -> Text {
    match (column, at) {
        // The folder of each file, which a short word says.
        (Column::Folder, Where::Recent) => t!("atlas-column-in"),
        (Column::Owner, Where::Shared) => t!("atlas-column-shared-by"),
        _ => words::label(column),
    }
}

/// How wide `column` is at the place `at`, whose rows stand in groups by
/// `groups`, before anybody changed it.
#[must_use]
pub fn width(column: Column, at: &Where, groups: Groups) -> Length {
    // What the folders at the top of the main disk are for is a line of
    // words, and their names are short.
    let is_main_disk = matches!(at, Where::Folder(path) if path == "/");
    Length::Fixed(match column {
        Column::Name if is_main_disk => 250.0,
        Column::Kind if is_main_disk => return Length::Fill,
        // The name has what the others leave.
        Column::Name => return Length::Fill,
        // The headings over the rows have the days.
        Column::Opened if groups == Groups::Day => 96.0,
        // What is left is shared with the name: a folder's name may be long.
        Column::Folder if *at == Where::Recent => return Length::Fill,
        Column::Changed | Column::Made | Column::Deleted | Column::Opened => 136.0,
        Column::Kind | Column::From => 124.0,
        Column::Size | Column::Ending => 72.0,
        Column::Owner if *at == Where::Shared => 136.0,
        Column::Owner => 88.0,
        Column::Rights | Column::Goes => 96.0,
        Column::Folder => 200.0,
        // An order and nothing to show: no table offers it.
        Column::Best => 0.0,
    })
}

/// How the table of a folder at `at` that is shown as `view` lays its
/// columns out.
#[must_use]
pub fn layout(view: &View, at: &Where, kept: &Kept) -> ColumnLayout {
    let offered = offered(at);
    let shown = view.columns.iter().filter(|column| offered.contains(column));
    let others = offered.iter().filter(|column| !view.columns.contains(column));
    let order = shown.chain(others).copied();
    let layout = ColumnLayout::new().order(order);
    offered.iter().fold(layout, |layout, &column| {
        // The name is always there.
        let hides = column != Column::Name && !view.columns.contains(&column);
        let layout = layout.hidden(column, hides);
        match kept.width(column) {
            Some(px) => layout.width(column, Length::Fixed(px)),
            None => layout,
        }
    })
}

/// The columns that show by `layout`, in their order.
#[must_use]
pub fn shown(layout: &ColumnLayout, at: &Where) -> Vec<Column> {
    let shows = |column: &Column| layout.is_hidden(column) != Some(true);
    let mut shown: Vec<Column> = offered(at).iter().copied().filter(shows).collect();
    // Those the layout does not name keep their places behind the others.
    shown.sort_by_key(|column| layout.position(column).unwrap_or(usize::MAX));
    shown
}

/// The widths that somebody gave the columns in `layout`.
#[must_use]
pub fn widths(layout: &ColumnLayout, at: &Where) -> Vec<(Column, f64)> {
    let given = |&column: &Column| match layout.width_of(&column) {
        Some(Length::Fixed(px)) => Some((column, px)),
        _ => None,
    };
    offered(at).iter().filter_map(given).collect()
}

#[cfg(test)]
mod tests {
    use file_kit::places::{Places, Where};
    use file_kit::views;
    use settings_file::files::Files;

    use super::*;

    #[test]
    fn a_layout_says_which_columns_show_and_in_which_order() {
        let at = Where::Folder("/users/alex/taxes".into());
        let places = Places::new("/users/alex");
        let view = views::first(&at, &Files::default(), &places);
        let mut kept = Kept::default();
        let first = layout(&view, &at, &kept);
        assert_eq!(shown(&first, &at), view.columns);
        assert_eq!(first.is_hidden(&Column::Owner), Some(true));
        assert_eq!(widths(&first, &at), []);

        let changed = first
            .order([Column::Name, Column::Size, Column::Owner, Column::Changed, Column::Kind])
            .hidden(Column::Owner, false)
            .hidden(Column::Kind, true)
            .width(Column::Size, Length::Fixed(90.0));
        let columns = shown(&changed, &at);
        assert_eq!(columns, [Column::Name, Column::Size, Column::Owner, Column::Changed]);
        assert_eq!(widths(&changed, &at), [(Column::Size, 90.0)]);

        kept.widths.insert("size".into(), 90.0);
        let again = layout(&View { columns: columns.clone(), ..view }, &at, &kept);
        assert_eq!(shown(&again, &at), columns);
        assert_eq!(widths(&again, &at), [(Column::Size, 90.0)]);
    }
}
