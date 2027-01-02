// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Collections: `list(items, row)`, which shows any number of items by
//! describing only the rows in view (section 13.1 of the design).
//!
//! A list keeps two methods of the component whose view shows it: one
//! gives the items, the other describes one item's row. The window host
//! calls `row` for the rows in view and a screen around them, with no call
//! of `view`, so a list of a million notes costs what its screen of rows
//! costs. The list's widget keeps where it is scrolled to, its rows'
//! heights, the keyboard's row and its sections' folds; the app keeps the
//! [`Selection`], which each click and key changes by a [`SelectionChange`].

mod arranging;
mod browser;
mod busy;
mod by_position;
mod checks;
mod choice;
mod described;
mod drag;
mod entries;
mod find;
mod frame;
mod grid;
pub(crate) mod heights;
mod index;
mod input;
mod kept;
mod list;
mod marks;
mod moves;
mod news;
mod options;
mod paged;
mod paint;
mod press;
mod rename;
mod reorder;
mod reveal;
mod row;
mod row_edit;
mod selecting;
mod selection;
mod sizing;
mod source;
mod space;
mod state;
mod steady;
mod table;
mod ticks;
mod tree;
mod visible;
mod wide;
mod widget;

#[cfg(all(test, feature = "testing"))]
mod arranged_drag_tests;
#[cfg(all(test, feature = "testing"))]
mod badge_tests;
#[cfg(all(test, feature = "testing"))]
mod busy_tests;
#[cfg(all(test, feature = "testing"))]
mod choosing_tests;
#[cfg(all(test, feature = "testing"))]
mod described_tests;
#[cfg(all(test, feature = "testing"))]
mod drag_tests;
#[cfg(all(test, feature = "testing"))]
mod news_tests;
#[cfg(all(test, feature = "testing"))]
mod paged_tests;
#[cfg(all(test, feature = "testing"))]
mod rename_shapes_tests;
#[cfg(all(test, feature = "testing"))]
mod rename_tests;
#[cfg(all(test, feature = "testing"))]
mod repeat_tests;
#[cfg(all(test, feature = "testing"))]
mod scrolling_tests;
#[cfg(all(test, feature = "testing"))]
mod sizing_tests;
#[cfg(all(test, feature = "testing"))]
mod sorted_tests;
#[cfg(all(test, feature = "testing"))]
mod steady_tests;
#[cfg(all(test, feature = "testing"))]
mod tests;
#[cfg(all(test, feature = "testing"))]
mod tick_tests;
#[cfg(all(test, feature = "testing"))]
mod views_tests;
#[cfg(all(test, feature = "testing"))]
mod wide_tests;

pub use browser::{BrowserColumn, ColumnBrowser, browser_column, column_browser};
pub use by_position::{PagedList, PagedTable, paged_list, paged_table};
pub(crate) use entries::Entry;
pub(crate) use find::Found;
pub use grid::{GridColumns, GridFlow, GridList, grid_list};
pub(crate) use heights::Heights;
pub(crate) use list::{Filled, ListKind};
pub use list::{List, list};
pub use marks::{MarkKind, ScrollMark};
pub use moves::{Move, Place};
pub use paged::{Need, Paged, Ranges};
pub(crate) use rename::{first_texts, with_field};
pub(crate) use row::RowKind;
pub use row_edit::{RowEdit, row_edit};
pub use selecting::Selecting;
pub use selection::{Selection, SelectionChange};
pub use source::{Activate, IntoItems, IntoSections, Items, ItemsMethod, SectionsMethod};
pub(crate) use source::{ListSource, Snapshot};
pub use state::RowState;
pub(crate) use state::{Apart, RowLook};
pub(crate) use steady::{Picture, Pictures};
pub(crate) use table::list_of as table_list;
pub use table::{
    ColumnLayout, MOST_SORTS, Sort, Sorts, Table, TableColumn, TreeTable, table, table_column,
    table_copy,
};
pub use ticks::TickState;
pub(crate) use ticks::Ticked;
pub use tree::{ChildrenMethod, IntoTreeChildren, Tree, TreeAnswer, TreeChildren, tree};
pub use visible::Visible;
pub(crate) use widget::{EntryKey, ListWidget};
