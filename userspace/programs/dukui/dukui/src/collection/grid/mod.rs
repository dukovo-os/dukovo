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
mod keys;
mod rows;
mod source;
#[cfg(all(test, feature = "testing"))]
mod tests;

use std::fmt;
use std::hash::Hash;
use std::rc::Rc;

use crate::Component;
use crate::element::{Element, IntoElement, Kind};
use crate::style::Outline;

use super::list::{List, ListKind, list};
use super::options::list_options;
use super::source::{ItemsMethod, ListSource};
use source::Cells;

/// How many cells a row holds until `.columns` says another number.
const DEFAULT_COLUMNS: usize = 4;

/// A grid list being described: a list of rows of cells.
pub struct GridList<T: Component, I, K = I, S = ()> {
    list: List<T, I, K, S>,
    columns: usize,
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
    GridList { list: list(items, cell), columns: DEFAULT_COLUMNS }
}

impl<T, I, K, S> GridList<T, I, K, S>
where
    T: Component,
    I: Clone + PartialEq + 'static,
    K: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
    S: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
{
    /// How many cells a row holds, at least one.
    #[must_use]
    pub fn columns(mut self, columns: usize) -> GridList<T, I, K, S> {
        self.columns = columns.max(1);
        self
    }
}

list_options!(GridList { columns });

impl<T, I, K, S> IntoElement<T::Command> for GridList<T, I, K, S>
where
    T: Component,
    I: Clone + PartialEq + 'static,
    K: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
    S: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
{
    fn into_element(self) -> Element<T::Command> {
        let made = self.list.made;
        let (list, scrolling, drag) = self.list.into_parts();
        let source: Rc<dyn ListSource> = Rc::new(Cells { list, columns: self.columns });
        let kind = ListKind { source, scrolling, filled: None };
        let element = Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
            .made(made)
            .modified(|modifiers| modifiers.clip = Some(Outline::Rect));
        drag.apply(element)
    }
}
