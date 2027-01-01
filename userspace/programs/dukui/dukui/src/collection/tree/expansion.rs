// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Expanding and collapsing a tree's items, and where an item stands
//! (section 13.3): what its list widget asks of the source.
//!
//! Where the widget keeps the expansion, a change waits in the snapshot
//! for the next read, which has the component to ask for children, and
//! the list reads again at once. Where the app keeps it, the change is the
//! command that gives the app its new set.

use std::fmt::Debug;
use std::hash::Hash;
use std::ops::Range;

use crate::Keys;
use crate::command::Commands;
use crate::element::Act;

use super::super::source::{Gesture, ListSource, Snapshot};
use super::branches::{Branches, Expansion, Place};
use super::flatten::{Node, end_of_subtree, parent};
use super::row::{ARROW, arrow_start};
use super::source::{Held, Kept, Pending, TreeSource};

impl<T, C, K> TreeSource<T, C, K>
where
    T: 'static,
    C: Commands,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
{
    /// The change that selects item `index` in place of the selected items
    /// under it, which collapsing hides, if there are any.
    fn select_for_collapse(&self, held: &Held<K>, index: usize) -> Option<Act> {
        let end = end_of_subtree(&held.rows, index);
        let selected = self.inner.selected_indices(&held.inner);
        selected.iter().any(|at| *at > index && *at < end).then_some(())?;
        self.inner.select(&held.inner, Gesture::Collapse { folder: index, end })
    }
}

impl<T, C, K> Branches for TreeSource<T, C, K>
where
    T: 'static,
    C: Commands,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
{
    fn place(&self, snapshot: &Snapshot, index: usize) -> Option<Place> {
        let held = Self::held(snapshot)?;
        let node = held.rows.get(index)?;
        Some(Place {
            level: node.level,
            expanded: Self::branch(held, node).map(|branch| branch.expanded),
            position: node.position,
            siblings: node.siblings,
        })
    }

    fn expand(&self, snapshot: &Snapshot, index: usize, open: bool) -> Expansion {
        let Some(held) = Self::held(snapshot) else { return Expansion::default() };
        let Some(node) = held.rows.get(index).filter(|_| !self.ended(snapshot, index)) else {
            return Expansion::default();
        };
        if Self::branch(held, node).is_none_or(|branch| branch.expanded == open) {
            return Expansion::default();
        }
        let mut acts: Vec<Act> = Vec::new();
        if !open {
            acts.extend(self.select_for_collapse(held, index));
        }
        match &self.expansion {
            Kept::Widget => {
                held.pending.borrow_mut().push(Pending::Toggle(node.key.clone(), open));
                Expansion { acts, reread: true }
            }
            Kept::App(expanded, make) => {
                let others = expanded.iter().filter(|key| **key != node.key).cloned();
                let now: Keys<K> = if open {
                    others.chain([node.key.clone()]).collect()
                } else {
                    others.collect()
                };
                acts.push(Self::act(make(now)));
                Expansion { acts, reread: false }
            }
        }
    }

    fn expand_all(&self, snapshot: &Snapshot, index: usize) -> Expansion {
        let Some(held) = Self::held(snapshot) else { return Expansion::default() };
        let branch = |node: &&Node<K>| Self::branch(held, node).is_some();
        let Some(node) =
            held.rows.get(index).filter(branch).filter(|_| !self.ended(snapshot, index))
        else {
            return Expansion::default();
        };
        held.pending.borrow_mut().push(Pending::OpenAll(node.key.clone()));
        Expansion { acts: Vec::new(), reread: true }
    }

    fn subtree(&self, snapshot: &Snapshot, index: usize) -> Range<usize> {
        Self::held(snapshot).map_or(index..index, |held| index..end_of_subtree(&held.rows, index))
    }

    fn collapse(&self, snapshot: &Snapshot, indices: &[usize]) -> Expansion {
        let Some(held) = Self::held(snapshot) else { return Expansion::default() };
        let open = |index: &&usize| held.rows.get(**index).is_some_and(Node::is_open);
        let nodes: Vec<&Node<K>> =
            indices.iter().filter(open).filter_map(|index| held.rows.get(*index)).collect();
        if nodes.is_empty() {
            return Expansion::default();
        }
        match &self.expansion {
            Kept::Widget => {
                let toggles = nodes.iter().map(|node| Pending::Toggle(node.key.clone(), false));
                held.pending.borrow_mut().extend(toggles);
                Expansion { acts: Vec::new(), reread: true }
            }
            Kept::App(expanded, make) => {
                let kept =
                    expanded.iter().filter(|key| !nodes.iter().any(|node| node.key == **key));
                let act = Self::act(make(kept.cloned().collect()));
                Expansion { acts: vec![act], reread: false }
            }
        }
    }

    fn parent(&self, snapshot: &Snapshot, index: usize) -> Option<usize> {
        parent(&Self::held(snapshot)?.rows, index)
    }

    fn folder_ended_by(&self, snapshot: &Snapshot, index: usize) -> Option<usize> {
        let rows = &Self::held(snapshot)?.rows;
        let level = rows.get(index)?.level;
        if rows.get(index + 1).is_some_and(|next| next.level >= level) {
            return None;
        }
        parent(rows, index)
    }

    fn first_child(&self, snapshot: &Snapshot, index: usize) -> Option<usize> {
        let rows = &Self::held(snapshot)?.rows;
        let node = rows.get(index)?;
        let below = rows.get(index + 1)?;
        (node.is_open() && below.level > node.level).then_some(index + 1)
    }

    fn on_arrow(&self, snapshot: &Snapshot, index: usize, from_start: f64) -> bool {
        let Some(held) = Self::held(snapshot) else { return false };
        let Some(node) = held.rows.get(index) else { return false };
        let start = arrow_start(node.level);
        Self::branch(held, node).is_some() && (start..start + ARROW).contains(&from_start)
    }

    fn sends(&self, snapshot: &Snapshot) -> Vec<Act> {
        Self::held(snapshot).map_or_else(Vec::new, |held| held.sends.clone())
    }
}
