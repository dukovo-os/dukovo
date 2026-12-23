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

use std::any::Any;
use std::ops::Range;
use std::rc::Rc;

use crate::access::Role;
use crate::drag::PlaceAny;
use crate::element::{Act, Node};
use crate::key::ElementKey;
use crate::text::Text;

use super::super::drag::Spot;
use super::super::entries::Entry;
use super::super::marks::Aids;
use super::super::moves::Step;
use super::super::source::{Folds, Gesture, ListSource, Selects, Snapshot};
use super::cells::{CellKind, RowKind};
use super::rows::{Rows, section_rows};
use super::{GridColumns, Shape};

/// What a grid keeps in the snapshot it gives the list.
struct Held {
    /// The snapshot of the items, as the list source read them.
    items: Snapshot,
    rows: Rc<Rows>,
}

/// A list's source whose entries are rows of cells.
pub(super) struct Cells {
    list: Rc<dyn ListSource>,
    columns: usize,
}

impl Cells {
    /// The items of `list` in cells laid out as `shape` says.
    pub(super) fn new(list: Rc<dyn ListSource>, shape: Shape) -> Cells {
        let columns = match shape.columns {
            GridColumns::Count(count) => count.max(1),
            GridColumns::Spread(_) | GridColumns::Fill(_) => 1,
        };
        Cells { list, columns }
    }

    fn held(snapshot: &Snapshot) -> Option<&Held> {
        snapshot.held.downcast_ref::<Held>()
    }
}

impl ListSource for Cells {
    fn owner_type(&self) -> &'static str {
        self.list.owner_type()
    }

    fn read(&self, owner: &dyn Any, last: Option<&Snapshot>) -> Option<Snapshot> {
        let last = last.and_then(Self::held);
        let items = self.list.read(owner, last.map(|last| &last.items))?;
        let same_rows = |last: &Held| {
            !items.changed && last.items.sections == items.sections && last.items.len == items.len
        };
        let rows = match last {
            Some(last) if same_rows(last) => Rc::clone(&last.rows),
            _ => Rc::new(Rows::new(self.columns, items.len, items.sections.as_deref())),
        };
        let sections =
            items.sections.as_deref().map(|counts| section_rows(self.columns, counts).into());
        let (len, changed) = (rows.len(), items.changed);
        // A change of items moves the cells of every row after it.
        Some(Snapshot {
            held: Rc::new(Held { items, rows }),
            len,
            sections,
            changed,
            changes: None,
        })
    }

    fn describe(&self, owner: &dyn Any, snapshot: &Snapshot, entry: Entry) -> Option<Rc<Node>> {
        let held = Self::held(snapshot)?;
        let Entry::Item(row) = entry else {
            return self.list.describe(owner, &held.items, entry);
        };
        let (first, count) = held.rows.get(row)?;
        let cells = (first..first + count)
            .map(|item| {
                let content = self.list.describe(owner, &held.items, Entry::Item(item))?;
                let selected = self.list.selected(&held.items, item);
                Some(CellKind { position: item + 1, count: held.items.len, selected }.node(content))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(RowKind { columns: self.columns }.node(cells))
    }

    fn row_name(&self, _owner: &dyn Any, _snapshot: &Snapshot, _index: usize) -> Option<Text> {
        None
    }

    fn names_rows(&self) -> bool {
        false
    }

    fn key(&self, snapshot: &Snapshot, row: usize) -> ElementKey {
        let Some(held) = Self::held(snapshot) else { return ElementKey::new(row) };
        match held.rows.get(row) {
            Some((first, _)) => self.list.key(&held.items, first),
            None => ElementKey::new(row),
        }
    }

    fn position(&self, snapshot: &Snapshot, key: &ElementKey) -> Option<usize> {
        let held = Self::held(snapshot)?;
        held.rows.row_of(self.list.position(&held.items, key)?)
    }

    fn item_key(&self, snapshot: &Snapshot, item: usize) -> ElementKey {
        Self::held(snapshot)
            .map_or_else(|| ElementKey::new(item), |held| self.list.key(&held.items, item))
    }

    fn item_position(&self, snapshot: &Snapshot, key: &ElementKey) -> Option<usize> {
        self.list.position(&Self::held(snapshot)?.items, key)
    }

    fn section_key(&self, snapshot: &Snapshot, section: usize) -> Option<ElementKey> {
        self.list.section_key(&Self::held(snapshot)?.items, section)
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
        Self::held(snapshot).map_or_else(Vec::new, |held| self.list.selected_indices(&held.items))
    }

    fn item_selected(&self, snapshot: &Snapshot, item: usize) -> bool {
        Self::held(snapshot).is_some_and(|held| self.list.selected(&held.items, item))
    }

    fn anchor(&self, snapshot: &Snapshot) -> Option<usize> {
        self.list.anchor(&Self::held(snapshot)?.items)
    }

    fn selection_start(&self) -> Option<ElementKey> {
        self.list.selection_start()
    }

    fn select(&self, snapshot: &Snapshot, gesture: Gesture) -> Option<Act> {
        self.list.select(&Self::held(snapshot)?.items, gesture)
    }

    fn pruned(&self, snapshot: &Snapshot) -> Option<Act> {
        self.list.pruned(&Self::held(snapshot)?.items)
    }

    fn activate(&self, snapshot: &Snapshot, item: usize) -> Option<Act> {
        self.list.activate(&Self::held(snapshot)?.items, item)
    }

    fn activations(
        &self,
        owner: &dyn Any,
        snapshot: &Snapshot,
        entries: &[Entry],
    ) -> Vec<(usize, Act)> {
        let Some(held) = Self::held(snapshot) else { return Vec::new() };
        // The grid's entries are its rows; the list under it counts items.
        let items: Vec<Entry> = entries
            .iter()
            .flat_map(|entry| match *entry {
                Entry::Item(row) => held
                    .rows
                    .get(row)
                    .map_or(0..0, |(first, count)| first..first + count)
                    .map(Entry::Item)
                    .collect(),
                Entry::Header(section) => vec![Entry::Header(section)],
            })
            .collect();
        self.list.activations(owner, &held.items, &items)
    }

    fn keys_of(&self, snapshot: &Snapshot, indices: &[usize]) -> Option<Rc<dyn Any>> {
        self.list.keys_of(&Self::held(snapshot)?.items, indices)
    }

    fn place_of(&self, snapshot: &Snapshot, spot: Spot) -> Option<PlaceAny> {
        self.list.place_of(&Self::held(snapshot)?.items, spot)
    }

    fn drops_on_rows(&self) -> bool {
        true
    }

    fn drags(&self) -> bool {
        self.list.drags()
    }

    fn reorders(&self) -> Option<bool> {
        None
    }

    fn reorder(&self, _snapshot: &Snapshot, _moved: &[usize], _step: Step) -> Option<Act> {
        None
    }

    fn visible(
        &self,
        snapshot: &Snapshot,
        shown: Range<usize>,
        ahead: Range<usize>,
    ) -> Option<Act> {
        let held = Self::held(snapshot)?;
        let items = |rows: Range<usize>| {
            let (first, _) = held.rows.get(rows.start)?;
            let (last, count) = held.rows.get(rows.end.checked_sub(1)?)?;
            Some(first..last + count)
        };
        self.list.visible(&held.items, items(shown)?, items(ahead)?)
    }

    fn near_end(&self) -> Option<Act> {
        self.list.near_end()
    }

    fn folds(&self) -> Folds {
        self.list.folds()
    }

    fn folded(&self, snapshot: &Snapshot, folded: &[usize]) -> Option<Act> {
        self.list.folded(&Self::held(snapshot)?.items, folded)
    }

    fn empty(&self) -> Option<Rc<Node>> {
        self.list.empty()
    }

    fn aids(&self, owner: &dyn Any, snapshot: &Snapshot) -> Aids {
        Self::held(snapshot).map_or_else(Aids::default, |held| self.list.aids(owner, &held.items))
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

    fn columns(&self) -> usize {
        self.columns
    }

    fn item_of(&self, snapshot: &Snapshot, row: usize, cell: usize) -> usize {
        match Self::held(snapshot).and_then(|held| held.rows.get(row)) {
            Some((first, count)) => first + cell.min(count.saturating_sub(1)),
            None => row,
        }
    }

    fn row_of(&self, snapshot: &Snapshot, item: usize) -> Option<usize> {
        Self::held(snapshot)?.rows.row_of(item)
    }

    fn items(&self, snapshot: &Snapshot) -> usize {
        Self::held(snapshot).map_or(0, |held| held.items.len)
    }
}
