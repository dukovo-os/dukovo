// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `grid_list(items, cell)`: a list whose items sit in rows of cells, as
//! the icon view of a file manager shows them (section 13.1 of the
//! design).
//!
//! A grid list is a [`List`] over the grid's rows. `source.rs` makes the
//! list's source from the one `list` makes: it describes a row as its
//! cells, each the item the app described, and turns the rows' places into
//! the items' (`rows.rs`). The list widget keeps the cell the keyboard is
//! on (`keys.rs`), and a row lays its cells in equal columns (`cells.rs`).
//! When an item is selected and not the one under the pointer, read
//! `source.rs`: a row never shows a selection, each cell does.

mod cells;
mod columns;
mod keys;
mod rows;
mod source;
#[cfg(all(test, feature = "testing"))]
mod tests;

use std::fmt;
use std::hash::Hash;
use std::rc::Rc;

use dukui_tokens::Resolved;

use crate::element::{Element, IntoElement};
use crate::layout::Gap;
use crate::{Component, Text};

use super::list::{List, Parts, list};
use super::moves::Move;
use super::options::list_options;
use super::source::{ItemsMethod, ListSource, Snapshot};
use source::Cells;

pub(super) use columns::Across;
pub use columns::{GridColumns, GridFlow};

/// How many cells a row holds until `.columns` says another number.
const DEFAULT_COLUMNS: GridColumns = GridColumns::Count(4);

/// A grid list being described: a list of rows of cells.
pub struct GridList<T: Component, I, K = I, S = ()> {
    list: List<T, I, K, S>,
    shape: Shape,
}

/// How a grid list's cells are laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shape {
    pub(super) columns: GridColumns,
    pub(super) flow: GridFlow,
    /// The room between cells, across and down.
    pub(super) gap: Gap,
}

impl Shape {
    /// The cells side by side in `room`.
    pub(super) fn across(&self, room: f64, tokens: &Resolved) -> Across {
        Across::of(self.columns, self.gap.px(tokens), room)
    }
}

/// What a grid adds to a list whose rows hold several items.
pub(crate) trait Grid {
    /// How the cells are laid out.
    fn shape(&self) -> Shape;

    /// How many cells a full row of `snapshot` holds.
    fn cells(&self, snapshot: &Snapshot) -> usize;

    /// The items of `snapshot` in rows of `cells` cells; none when they
    /// are so already.
    fn split(&self, snapshot: &Snapshot, cells: usize) -> Option<Snapshot>;

    /// How many items the row `row` of `snapshot` holds.
    fn held(&self, snapshot: &Snapshot, row: usize) -> usize;

    /// The cell of its row that `item` is in.
    fn cell_of(&self, snapshot: &Snapshot, item: usize) -> usize;

    /// How many items each section holds, if there are sections: the
    /// snapshot's own count rows.
    fn sections(&self, snapshot: &Snapshot) -> Option<Rc<[usize]>>;
}

/// A grid list of the items `items` gives, each shown as `cell` describes
/// it: both are methods of the component whose view shows the grid, as a
/// list's are.
#[track_caller]
pub fn grid_list<T, I, M, R, E>(items: M, cell: R) -> GridList<T, I>
where
    T: Component,
    I: Clone + PartialEq + 'static,
    M: for<'a> ItemsMethod<'a, T, I> + 'static,
    R: Fn(&T, &I) -> E + 'static,
    E: IntoElement<T::Command>,
{
    let shape = Shape { columns: DEFAULT_COLUMNS, flow: GridFlow::default(), gap: Gap::Px(0.0) };
    GridList { list: list(items, cell), shape }
}

impl<T, I, K, S> GridList<T, I, K, S>
where
    T: Component,
    I: Clone + PartialEq + 'static,
    K: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
    S: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
{
    /// How many cells sit side by side: a number, or as many as fit at a
    /// width ([`GridColumns`]). Four, without this.
    #[must_use]
    pub fn columns(mut self, columns: impl Into<GridColumns>) -> GridList<T, I, K, S> {
        self.shape.columns = columns.into();
        self
    }

    /// Which way the items run: across each row, the default, or down each
    /// column of the view and on to the next one beside it.
    #[must_use]
    pub fn flow(mut self, flow: GridFlow) -> GridList<T, I, K, S> {
        self.shape.flow = flow;
        self
    }

    /// The least room between two cells, across and down; none, without
    /// this.
    #[must_use]
    pub fn gap(mut self, gap: impl Into<Gap>) -> GridList<T, I, K, S> {
        self.shape.gap = gap.into();
        self
    }

    /// The name a person finds an item by when typing to find, which also
    /// names its cell for the screen reader, as a list's `.row_name`.
    #[must_use]
    pub fn row_name<N: Into<Text>>(
        self,
        name: impl Fn(&T, &I) -> N + 'static,
    ) -> GridList<T, I, K, S> {
        GridList { list: self.list.row_name(name), ..self }
    }

    /// Lets the person move items, by dragging them between two others or
    /// with Alt and the arrows, as a list's `.reorder`.
    #[must_use]
    pub fn reorder(
        self,
        make: impl Fn(Move<K, S>) -> T::Command + 'static,
    ) -> GridList<T, I, K, S> {
        GridList { list: self.list.reorder(make), ..self }
    }

    /// Lets `.reorder`'s moves cross sections.
    #[must_use]
    pub fn reorder_across_sections(self) -> GridList<T, I, K, S> {
        GridList { list: self.list.reorder_across_sections(), ..self }
    }
}

list_options!(GridList { shape });

impl<T, I, K, S> IntoElement<T::Command> for GridList<T, I, K, S>
where
    T: Component,
    I: Clone + PartialEq + 'static,
    K: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
    S: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
{
    fn into_element(self) -> Element<T::Command> {
        let parts = self.list.into_parts();
        let source: Rc<dyn ListSource> = Rc::new(Cells::new(parts.source, self.shape));
        Parts { source, ..parts }.element()
    }
}
