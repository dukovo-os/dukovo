// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The source of a grid list's list: the source `list` makes, whose items
//! the grid lays out in rows of cells.
//!
//! The list's entries are the grid's rows, and its snapshot counts rows;
//! everything about an item (its key, whether it is selected, what it
//! sends) is the list source's, asked with the item's index in the items.
//! A click or a key names an item in a row by the cell it is on
//! (`ListSource::item_of`).
//!
//! How many cells a row holds may follow the grid's width, which only its
//! widget knows: when a layout has room for another number, the widget has
//! the snapshot it holds split again ([`Grid::split`]) and its rows
//! described anew, in the same frame.

use std::any::Any;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use crate::access::Role;
use crate::controls::menu::MenuArg;
use crate::drag::PlaceAny;
use crate::element::{Act, Node};
use crate::key::ElementKey;
use crate::text::Text;

use super::super::choice::Choice;
use super::super::drag::Spot;
use super::super::entries::Entry;
use super::super::marks::Aids;
use super::super::moves::Step;
use super::super::row_edit::Renames;
use super::super::selecting::Selecting;
use super::super::source::{Folds, Gesture, ListSource, Selects, Snapshot};
use super::super::state::{Apart, RowLook};
use super::cells::{CellKind, RowKind};
use super::rows::Rows;
use super::{Across, Grid, GridColumns, GridFlow, Shape};

/// How wide a grid is taken to be before its first layout, for the cells
/// the first fill describes.
const FIRST_ROOM: f64 = 800.0;

/// How many cells a column of a grid that scrolls sideways is taken to hold
/// before then.
const FIRST_CELLS: usize = 24;

/// What a grid keeps in the snapshot it gives the list.
struct Held {
    /// The snapshot of the items, as the list source read them.
    items: Snapshot,
    rows: Rc<Rows>,
}

/// A list's source whose entries are rows of cells.
pub(super) struct Cells {
    list: Rc<dyn ListSource>,
    shape: Shape,
    /// Whether the cells leave room for a check box.
    checks: Cell<bool>,
}

impl Cells {
    /// The items of `list` in cells laid out as `shape` says.
    pub(super) fn new(list: Rc<dyn ListSource>, shape: Shape) -> Cells {
        Cells { list, shape, checks: Cell::new(false) }
    }

    fn grid_of(snapshot: &Snapshot) -> Option<&Held> {
        snapshot.held.downcast_ref::<Held>()
    }

    /// Whether `items` stand in columns side by side: they run down, and no
    /// section needs a place of its own below another.
    fn runs_sideways(&self, items: &Snapshot) -> bool {
        self.shape.flow == GridFlow::Down && items.sections.is_none()
    }

    /// The rows of `items`, `cells` in each. Where the rows are columns
    /// side by side the items run through each of them.
    fn rows(&self, items: &Snapshot, cells: usize) -> Rows {
        let flow = if self.runs_sideways(items) { GridFlow::Across } else { self.shape.flow };
        Rows::new(cells, flow, items.len, items.sections.as_deref())
    }

    /// How many cells a row of a new snapshot of `items` holds: as many as
    /// the grid's last layout had room for, which `last` was split by,
    /// unless the view says how many.
    fn cells_since(&self, items: &Snapshot, last: Option<&Held>) -> usize {
        match (self.shape.columns, last) {
            _ if self.runs_sideways(items) => last.map_or(FIRST_CELLS, |last| last.rows.cells()),
            (GridColumns::Spread(_) | GridColumns::Fill(_), Some(last)) => last.rows.cells(),
            (columns, _) => Across::of(columns, 0.0, FIRST_ROOM).count,
        }
    }

    /// The list's snapshot of `items` in `rows`.
    fn snapshot(items: Snapshot, rows: Rc<Rows>, changed: bool) -> Snapshot {
        Snapshot {
            len: rows.len(),
            sections: items.sections.as_deref().map(|counts| rows.of_sections(counts).into()),
            changed,
            // A change of items moves the cells of every row after it.
            changes: None,
            held: Rc::new(Held { items, rows }),
        }
    }
}

impl Grid for Cells {
    fn shape(&self) -> Shape {
        self.shape
    }

    fn split(&self, snapshot: &Snapshot, cells: usize) -> Option<Snapshot> {
        let held = Self::grid_of(snapshot).filter(|held| held.rows.cells() != cells)?;
        let rows = self.rows(&held.items, cells);
        Some(Self::snapshot(held.items.clone(), Rc::new(rows), true))
    }

    fn sideways(&self, snapshot: &Snapshot) -> bool {
        Self::grid_of(snapshot).is_some_and(|held| self.runs_sideways(&held.items))
    }

    fn leave_check_room(&self, leave: bool) {
        self.checks.set(leave && self.shape.cells_fill());
    }

    fn held(&self, snapshot: &Snapshot, row: usize) -> usize {
        Self::grid_of(snapshot).and_then(|held| held.rows.held(row)).unwrap_or(0)
    }

    fn cell_of(&self, snapshot: &Snapshot, item: usize) -> usize {
        Self::grid_of(snapshot).and_then(|held| held.rows.place(item)).map_or(0, |(_, cell)| cell)
    }

    fn sections(&self, snapshot: &Snapshot) -> Option<Rc<[usize]>> {
        Self::grid_of(snapshot)?.items.sections.clone()
    }
}

impl ListSource for Cells {
    fn owner_type(&self) -> &'static str {
        self.list.owner_type()
    }

    fn read(&self, owner: &dyn Any, last: Option<&Snapshot>) -> Option<Snapshot> {
        let last = last.and_then(Self::grid_of);
        let items = self.list.read(owner, last.map(|last| &last.items))?;
        let rows = self.rows(&items, self.cells_since(&items, last));
        let (rows, changed) = match last.filter(|last| *last.rows == rows) {
            Some(last) => (Rc::clone(&last.rows), items.changed),
            None => (Rc::new(rows), last.is_some() || items.changed),
        };
        Some(Self::snapshot(items, rows, changed))
    }

    fn describe(&self, owner: &dyn Any, snapshot: &Snapshot, entry: Entry) -> Option<Rc<Node>> {
        let held = Self::grid_of(snapshot)?;
        let Entry::Item(row) = entry else {
            return self.list.describe(owner, &held.items, entry);
        };
        let cells = (0..held.rows.held(row)?)
            .map(|cell| {
                let item = held.rows.item(row, cell)?;
                let content = self.list.describe(owner, &held.items, Entry::Item(item))?;
                let selected = self.list.selected(&held.items, item);
                let look = self.list.look(owner, &held.items, item);
                let kind = CellKind {
                    position: item + 1,
                    count: held.items.len,
                    selected,
                    grounds: self.selecting().grounds(),
                    apart: look.as_ref().map_or(Apart::No, RowLook::apart),
                    name: None,
                    fills: self.shape.cells_fill(),
                    checks: self.checks.get(),
                };
                let name = self.list.row_name(owner, &held.items, item);
                Some(kind.node(content, name, look.and_then(|look| look.chip())))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(RowKind { shape: self.shape, down: self.runs_sideways(&held.items) }.node(cells))
    }

    fn row_name(&self, _owner: &dyn Any, _snapshot: &Snapshot, _index: usize) -> Option<Text> {
        None
    }

    fn names_rows(&self) -> bool {
        self.list.names_rows()
    }

    fn key(&self, snapshot: &Snapshot, row: usize) -> ElementKey {
        let Some(held) = Self::grid_of(snapshot) else { return ElementKey::new(row) };
        match held.rows.item(row, 0) {
            Some(first) => self.list.key(&held.items, first),
            None => ElementKey::new(row),
        }
    }

    fn position(&self, snapshot: &Snapshot, key: &ElementKey) -> Option<usize> {
        let held = Self::grid_of(snapshot)?;
        let (row, _) = held.rows.place(self.list.position(&held.items, key)?)?;
        Some(row)
    }

    fn item_key(&self, snapshot: &Snapshot, item: usize) -> ElementKey {
        Self::grid_of(snapshot)
            .map_or_else(|| ElementKey::new(item), |held| self.list.key(&held.items, item))
    }

    fn item_position(&self, snapshot: &Snapshot, key: &ElementKey) -> Option<usize> {
        self.list.position(&Self::grid_of(snapshot)?.items, key)
    }

    fn section_key(&self, snapshot: &Snapshot, section: usize) -> Option<ElementKey> {
        self.list.section_key(&Self::grid_of(snapshot)?.items, section)
    }

    fn selects(&self) -> Selects {
        self.list.selects()
    }

    /// A grid's rows are never selected as rows: each cell shows its own
    /// selection.
    fn selected(&self, _snapshot: &Snapshot, _row: usize) -> bool {
        false
    }

    fn selected_indices(&self, snapshot: &Snapshot) -> Vec<usize> {
        Self::grid_of(snapshot)
            .map_or_else(Vec::new, |held| self.list.selected_indices(&held.items))
    }

    fn item_selected(&self, snapshot: &Snapshot, item: usize) -> bool {
        Self::grid_of(snapshot).is_some_and(|held| self.list.selected(&held.items, item))
    }

    fn anchor(&self, snapshot: &Snapshot) -> Option<usize> {
        self.list.anchor(&Self::grid_of(snapshot)?.items)
    }

    fn selection_start(&self) -> Option<ElementKey> {
        self.list.selection_start()
    }

    fn select(&self, snapshot: &Snapshot, gesture: Gesture) -> Option<Act> {
        self.list.select(&Self::grid_of(snapshot)?.items, gesture)
    }

    fn selecting(&self) -> Selecting {
        self.list.selecting()
    }

    fn selection(&self) -> Option<Rc<dyn Any>> {
        self.list.selection()
    }

    fn choose(&self, snapshot: &Snapshot, choice: &Choice<'_>) -> Option<Act> {
        self.list.choose(&Self::grid_of(snapshot)?.items, choice)
    }

    fn middle(&self, snapshot: &Snapshot, item: usize) -> Option<Act> {
        self.list.middle(&Self::grid_of(snapshot)?.items, item)
    }

    fn zoom(&self, steps: i32) -> Option<Act> {
        self.list.zoom(steps)
    }

    fn pruned(&self, snapshot: &Snapshot) -> Option<Act> {
        self.list.pruned(&Self::grid_of(snapshot)?.items)
    }

    fn activate(&self, snapshot: &Snapshot, item: usize) -> Option<Act> {
        self.list.activate(&Self::grid_of(snapshot)?.items, item)
    }

    fn look(&self, owner: &dyn Any, snapshot: &Snapshot, item: usize) -> Option<RowLook> {
        self.list.look(owner, &Self::grid_of(snapshot)?.items, item)
    }

    fn activations(
        &self,
        owner: &dyn Any,
        snapshot: &Snapshot,
        entries: &[Entry],
    ) -> Vec<(usize, Act)> {
        let Some(held) = Self::grid_of(snapshot) else { return Vec::new() };
        // The grid's entries are its rows; the list under it counts items.
        let items: Vec<Entry> = entries
            .iter()
            .flat_map(|entry| match *entry {
                Entry::Item(row) => (0..held.rows.held(row).unwrap_or(0))
                    .filter_map(|cell| held.rows.item(row, cell).map(Entry::Item))
                    .collect(),
                Entry::Header(section) => vec![Entry::Header(section)],
            })
            .collect();
        self.list.activations(owner, &held.items, &items)
    }

    fn renames(&self) -> Option<&dyn Renames> {
        self.list.renames()
    }

    fn selects_several(&self) -> bool {
        self.list.selects_several()
    }

    fn item_name(&self, owner: &dyn Any, snapshot: &Snapshot, item: usize) -> Option<Text> {
        self.list.row_name(owner, &Self::grid_of(snapshot)?.items, item)
    }

    fn keys_of(&self, snapshot: &Snapshot, indices: &[usize]) -> Option<Rc<dyn Any>> {
        self.list.keys_of(&Self::grid_of(snapshot)?.items, indices)
    }

    fn place_of(&self, snapshot: &Snapshot, spot: Spot) -> Option<PlaceAny> {
        self.list.place_of(&Self::grid_of(snapshot)?.items, spot)
    }

    fn empty_menu(&self) -> Option<MenuArg> {
        self.list.empty_menu()
    }

    fn put(&self, snapshot: &Snapshot, moved: &[usize], spot: Spot) -> Option<Act> {
        self.list.put(&Self::grid_of(snapshot)?.items, moved, spot)
    }

    fn indices_of_keys(&self, snapshot: &Snapshot, keys: &dyn Any) -> Vec<usize> {
        Self::grid_of(snapshot)
            .map_or_else(Vec::new, |grid| self.list.indices_of_keys(&grid.items, keys))
    }

    fn springs(&self) -> bool {
        self.list.springs()
    }

    fn spring(&self, owner: &dyn Any, snapshot: &Snapshot, item: usize) -> Option<Act> {
        self.list.spring(owner, &Self::grid_of(snapshot)?.items, item)
    }

    fn spring_back(&self) -> Option<Act> {
        self.list.spring_back()
    }

    fn drops_on_rows(&self) -> bool {
        true
    }

    fn drops_in_order(&self) -> bool {
        self.list.drops_in_order()
    }

    fn drags(&self) -> bool {
        self.list.drags()
    }

    fn reorders(&self) -> Option<bool> {
        self.list.reorders()
    }

    fn reorder(&self, snapshot: &Snapshot, moved: &[usize], step: Step) -> Option<Act> {
        self.list.reorder(&Self::grid_of(snapshot)?.items, moved, step)
    }

    fn visible(
        &self,
        snapshot: &Snapshot,
        shown: Range<usize>,
        ahead: Range<usize>,
    ) -> Option<Act> {
        let held = Self::grid_of(snapshot)?;
        self.list.visible(&held.items, held.rows.span(shown)?, held.rows.span(ahead)?)
    }

    fn near_end(&self) -> Option<Act> {
        self.list.near_end()
    }

    fn folds(&self) -> Folds {
        self.list.folds()
    }

    fn folded(&self, snapshot: &Snapshot, folded: &[usize]) -> Option<Act> {
        self.list.folded(&Self::grid_of(snapshot)?.items, folded)
    }

    fn empty(&self) -> Option<Rc<Node>> {
        self.list.empty()
    }

    fn aids(&self, owner: &dyn Any, snapshot: &Snapshot) -> Aids {
        Self::grid_of(snapshot)
            .map_or_else(Aids::default, |held| self.list.aids(owner, &held.items))
    }

    fn section_index(&self) -> bool {
        self.list.section_index()
    }

    fn sections_zoom(&self) -> bool {
        self.list.sections_zoom()
    }

    fn item_role(&self) -> Role {
        Role::Row
    }

    fn list_role(&self) -> Option<Role> {
        Some(Role::Grid)
    }

    fn grid(&self) -> Option<&dyn Grid> {
        Some(self)
    }

    fn item_of(&self, snapshot: &Snapshot, row: usize, cell: usize) -> usize {
        let found = Self::grid_of(snapshot).and_then(|held| {
            let last = held.rows.held(row)?.checked_sub(1)?;
            held.rows.item(row, cell.min(last))
        });
        found.unwrap_or(row)
    }

    fn row_of(&self, snapshot: &Snapshot, item: usize) -> Option<usize> {
        Self::grid_of(snapshot)?.rows.place(item).map(|(row, _)| row)
    }

    fn items(&self, snapshot: &Snapshot) -> usize {
        Self::grid_of(snapshot).map_or(0, |held| held.items.len)
    }
}
