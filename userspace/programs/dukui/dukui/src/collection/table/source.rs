// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The source of a table's list: the source `list` makes, whose items the
//! reader hears as the rows of a table, directly under the table's node.

use std::any::Any;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use crate::access::Role;
use crate::controls::menu::MenuArg;
use crate::drag::PlaceAny;
use crate::element::{Act, Node};
use crate::key::ElementKey;
use crate::reconcile::Retained;
use crate::text::Text;

use super::super::by_position::Needs;
use super::super::choice::Choice;
use super::super::drag::Spot;
use super::super::entries::Entry;
use super::super::marks::Aids;
use super::super::moves::Step;
use super::super::row_edit::Renames;
use super::super::selecting::Selecting;
use super::super::source::{Folds, Gesture, ListSource, Selects, Snapshot};
use super::super::state::RowLook;
use super::super::steady::Pictures;
use super::super::ticks::{TickRun, TickState};
use super::super::tree::{Branches, Expansion, Place};
use super::rows::place_again;
use super::shared::Shared;

/// A list's source whose rows are the rows of a table.
pub(super) struct Rows {
    pub(super) list: Rc<dyn ListSource>,
    pub(super) shared: Rc<Shared>,
}

impl ListSource for Rows {
    fn owner_type(&self) -> &'static str {
        self.list.owner_type()
    }

    fn read(
        &self,
        owner: &dyn Any,
        last: Option<&Snapshot>,
        hold: Option<&Pictures>,
    ) -> Option<Snapshot> {
        self.list.read(owner, last, hold)
    }

    fn steady(&self) -> bool {
        self.list.steady()
    }

    fn ended(&self, snapshot: &Snapshot, index: usize) -> bool {
        self.list.ended(snapshot, index)
    }

    fn describe(&self, owner: &dyn Any, snapshot: &Snapshot, entry: Entry) -> Option<Rc<Node>> {
        self.list.describe(owner, snapshot, entry)
    }

    fn row_name(&self, owner: &dyn Any, snapshot: &Snapshot, index: usize) -> Option<Text> {
        self.list.row_name(owner, snapshot, index)
    }

    fn names_rows(&self) -> bool {
        self.list.names_rows()
    }

    fn key(&self, snapshot: &Snapshot, index: usize) -> ElementKey {
        self.list.key(snapshot, index)
    }

    fn position(&self, snapshot: &Snapshot, key: &ElementKey) -> Option<usize> {
        self.list.position(snapshot, key)
    }

    fn position_since(&self, snapshot: &Snapshot, key: &ElementKey, was: usize) -> Option<usize> {
        self.list.position_since(snapshot, key, was)
    }

    fn position_if_arrived(&self, snapshot: &Snapshot, key: &ElementKey) -> Option<usize> {
        self.list.position_if_arrived(snapshot, key)
    }

    fn goes_on(&self, last: &Snapshot, now: &Snapshot) -> bool {
        self.list.goes_on(last, now)
    }

    fn rows_width(&self, room: f64) -> Option<f64> {
        let widths = self.shared.widths_in(&self.shared.arrange(), room);
        self.shared.is_wide().then(|| widths.into_iter().flatten().sum())
    }

    fn moved_across(&self, across: f64, room: f64, rows: &mut [Retained]) {
        if self.shared.is_wide() && self.shared.move_across(across, room) {
            for row in rows {
                place_again(row);
            }
        }
    }

    fn stays_across(&self) -> f64 {
        self.shared.stays()
    }

    fn section_key(&self, snapshot: &Snapshot, section: usize) -> Option<ElementKey> {
        self.list.section_key(snapshot, section)
    }

    fn selects(&self) -> Selects {
        self.list.selects()
    }

    fn selected(&self, snapshot: &Snapshot, index: usize) -> bool {
        self.list.selected(snapshot, index)
    }

    fn selected_indices(&self, snapshot: &Snapshot) -> Vec<usize> {
        self.list.selected_indices(snapshot)
    }

    fn anchor(&self, snapshot: &Snapshot) -> Option<usize> {
        self.list.anchor(snapshot)
    }

    fn selection_start(&self) -> Option<ElementKey> {
        self.list.selection_start()
    }

    fn select(&self, snapshot: &Snapshot, gesture: Gesture) -> Option<Act> {
        self.list.select(snapshot, gesture)
    }

    fn selecting(&self) -> Selecting {
        self.list.selecting()
    }

    fn ticks(&self) -> bool {
        self.list.ticks()
    }

    fn tick_states(
        &self,
        owner: &dyn Any,
        snapshot: &Snapshot,
        groups: &[Range<usize>],
    ) -> Vec<TickState> {
        self.list.tick_states(owner, snapshot, groups)
    }

    fn tick(
        &self,
        owner: &dyn Any,
        snapshot: &Snapshot,
        runs: &[TickRun],
        on: Option<bool>,
    ) -> Option<Act> {
        self.list.tick(owner, snapshot, runs, on)
    }

    fn no_ticks(&self) -> Option<Act> {
        self.list.no_ticks()
    }

    fn selection(&self) -> Option<Rc<dyn Any>> {
        self.list.selection()
    }

    fn choose(&self, snapshot: &Snapshot, choice: &Choice<'_>) -> Option<Act> {
        self.list.choose(snapshot, choice)
    }

    fn middle(&self, snapshot: &Snapshot, item: usize) -> Option<Act> {
        self.list.middle(snapshot, item)
    }

    fn zoom(&self, steps: i32) -> Option<Act> {
        self.list.zoom(steps)
    }

    fn pruned(&self, snapshot: &Snapshot) -> Option<Act> {
        self.list.pruned(snapshot)
    }

    fn activate(&self, snapshot: &Snapshot, index: usize) -> Option<Act> {
        self.list.activate(snapshot, index)
    }

    fn look(&self, owner: &dyn Any, snapshot: &Snapshot, item: usize) -> Option<RowLook> {
        self.list.look(owner, snapshot, item)
    }

    fn activations(
        &self,
        owner: &dyn Any,
        snapshot: &Snapshot,
        entries: &[Entry],
    ) -> Vec<(usize, Act)> {
        self.list.activations(owner, snapshot, entries)
    }

    fn renames(&self) -> Option<&dyn Renames> {
        self.list.renames()
    }

    fn keys_of(&self, snapshot: &Snapshot, indices: &[usize]) -> Option<Rc<dyn Any>> {
        self.list.keys_of(snapshot, indices)
    }

    fn place_of(&self, snapshot: &Snapshot, spot: Spot) -> Option<PlaceAny> {
        self.list.place_of(snapshot, spot)
    }

    fn empty_menu(&self) -> Option<MenuArg> {
        self.list.empty_menu()
    }

    fn put(&self, snapshot: &Snapshot, moved: &[usize], spot: Spot) -> Option<Act> {
        self.list.put(snapshot, moved, spot)
    }

    fn indices_of_keys(&self, snapshot: &Snapshot, keys: &dyn Any) -> Vec<usize> {
        self.list.indices_of_keys(snapshot, keys)
    }

    fn springs(&self) -> bool {
        self.list.springs()
    }

    fn spring(&self, owner: &dyn Any, snapshot: &Snapshot, item: usize) -> Option<Act> {
        self.list.spring(owner, snapshot, item)
    }

    fn spring_back(&self) -> Option<Act> {
        self.list.spring_back()
    }

    fn drops_on_rows(&self) -> bool {
        self.list.drops_on_rows()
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
        self.list.reorder(snapshot, moved, step)
    }

    fn visible(
        &self,
        snapshot: &Snapshot,
        shown: Range<usize>,
        ahead: Range<usize>,
    ) -> Option<Act> {
        self.list.visible(snapshot, shown, ahead)
    }

    fn tree(&self) -> Option<&dyn Branches> {
        self.list.tree().map(|_| self as &dyn Branches)
    }

    fn even(&self) -> bool {
        self.list.even()
    }

    fn stands_in(&self, snapshot: &Snapshot, index: usize) -> bool {
        self.list.stands_in(snapshot, index)
    }

    fn needs(
        &self,
        snapshot: &Snapshot,
        shown: Range<usize>,
        ahead: Range<usize>,
        needs: &mut Needs,
        now: Duration,
    ) -> Vec<Act> {
        self.list.needs(snapshot, shown, ahead, needs, now)
    }

    fn near_end(&self) -> Option<Act> {
        self.list.near_end()
    }

    fn folds(&self) -> Folds {
        self.list.folds()
    }

    fn folded(&self, snapshot: &Snapshot, folded: &[usize]) -> Option<Act> {
        self.list.folded(snapshot, folded)
    }

    fn empty(&self) -> Option<Rc<Node>> {
        self.list.empty()
    }

    fn aids(&self, owner: &dyn Any, snapshot: &Snapshot) -> Aids {
        self.list.aids(owner, snapshot)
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
        None
    }
}

/// The rows of a table of a tree, which are the list's but for the arrow: it
/// is in the cell that names the row, wherever that is.
impl Branches for Rows {
    fn place(&self, snapshot: &Snapshot, index: usize) -> Option<Place> {
        self.list.tree()?.place(snapshot, index)
    }

    fn expand(&self, snapshot: &Snapshot, index: usize, open: bool) -> Expansion {
        self.list.tree().map_or_else(Default::default, |tree| tree.expand(snapshot, index, open))
    }

    fn expand_all(&self, snapshot: &Snapshot, index: usize) -> Expansion {
        self.list.tree().map_or_else(Default::default, |tree| tree.expand_all(snapshot, index))
    }

    fn subtree(&self, snapshot: &Snapshot, index: usize) -> Range<usize> {
        self.list.tree().map_or(index..index + 1, |tree| tree.subtree(snapshot, index))
    }

    fn collapse(&self, snapshot: &Snapshot, indices: &[usize]) -> Expansion {
        self.list.tree().map_or_else(Default::default, |tree| tree.collapse(snapshot, indices))
    }

    fn parent(&self, snapshot: &Snapshot, index: usize) -> Option<usize> {
        self.list.tree()?.parent(snapshot, index)
    }

    fn first_child(&self, snapshot: &Snapshot, index: usize) -> Option<usize> {
        self.list.tree()?.first_child(snapshot, index)
    }

    fn folder_ended_by(&self, snapshot: &Snapshot, index: usize) -> Option<usize> {
        self.list.tree()?.folder_ended_by(snapshot, index)
    }

    fn on_arrow(&self, snapshot: &Snapshot, index: usize, from_start: f64) -> bool {
        let from_name = from_start - self.shared.names_from.get();
        self.list.tree().is_some_and(|tree| tree.on_arrow(snapshot, index, from_name))
    }

    fn sends(&self, snapshot: &Snapshot) -> Vec<Act> {
        self.list.tree().map_or_else(Default::default, |tree| tree.sends(snapshot))
    }
}
