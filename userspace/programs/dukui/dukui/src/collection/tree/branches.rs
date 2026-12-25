// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a list's widget asks of a tree's source beyond a list's (section
//! 13.3): where an item stands in the tree, and what expanding it, or
//! collapsing it, or expanding all below it asks of the app.

use std::ops::Range;

use crate::element::Act;

use super::super::source::Snapshot;

/// Where an item stands in a tree, as the screen reader hears it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// How deep the item is, from 1 for a root.
    pub(crate) level: usize,
    /// Whether the item shows its children, if it is not a leaf.
    pub(crate) expanded: Option<bool>,
    /// The item's place among its siblings, from 1.
    pub(crate) position: usize,
    /// How many siblings it has, itself included.
    pub(crate) siblings: usize,
}

/// What expanding or collapsing asks of the list.
#[derive(Default)]
pub(crate) struct Expansion {
    /// The commands to send, in order.
    pub(crate) acts: Vec<Act>,
    /// Whether the list's items are read again: the tree's own state
    /// changed, which no command tells the app of.
    pub(crate) reread: bool,
}

/// A tree's source, as the list widget reaches it through
/// `ListSource::tree`.
pub(crate) trait Branches {
    /// Where item `index` stands.
    fn place(&self, snapshot: &Snapshot, index: usize) -> Option<Place>;

    /// What expanding item `index` (`open`) or collapsing it asks, if it
    /// is a branch that is not already so. Collapsing moves the selection
    /// to the item when it holds a selected descendant.
    fn expand(&self, snapshot: &Snapshot, index: usize, open: bool) -> Expansion;

    /// What expanding item `index` and every branch below it asks.
    fn expand_all(&self, snapshot: &Snapshot, index: usize) -> Expansion;

    /// The rows of item `index` and what shows under it.
    fn subtree(&self, snapshot: &Snapshot, index: usize) -> Range<usize>;

    /// What collapsing the items `indices` together asks.
    fn collapse(&self, snapshot: &Snapshot, indices: &[usize]) -> Expansion;

    /// The item `index` hangs from.
    fn parent(&self, snapshot: &Snapshot, index: usize) -> Option<usize>;

    /// The first child of item `index`, if it is expanded and has one.
    fn first_child(&self, snapshot: &Snapshot, index: usize) -> Option<usize>;

    /// The item `index` hangs from, when `index` is its last row: what a
    /// drop just past the row goes to the end of.
    fn folder_ended_by(&self, snapshot: &Snapshot, index: usize) -> Option<usize>;

    /// Whether a press `from_start` logical pixels from the row's start
    /// edge is on the arrow of item `index`.
    fn on_arrow(&self, snapshot: &Snapshot, index: usize, from_start: f64) -> bool;

    /// The commands the app is owed for what `snapshot` shows: `.on_expand`'s
    /// for each item that began waiting for its children, and the
    /// expansion `*` asked for where the app keeps it.
    fn sends(&self, snapshot: &Snapshot) -> Vec<Act>;
}
