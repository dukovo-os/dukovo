// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the rows change: by what the thread found, and by what the window
//! had done itself.
//!
//! What the person did shows in the frame in which docd says that it is
//! done, before the watch on the folder tells of it: [`Folder::take_out`]
//! has rows leave at once. The thread may still tell of a file it looked at
//! a moment earlier, so each look has the window's turn it began in, and
//! one that began before the row was taken out says nothing about it.

use std::collections::HashSet;
use std::sync::Arc;

use dukui::{Component, Cx};

use super::news::Change;
use super::{AT_ONCE, Count, Folder, Heard, Inside, Item, What};
use crate::names::Name;

impl Count {
    pub(super) fn add(&mut self, item: &Item) {
        self.turn(item, usize::wrapping_add, u64::wrapping_add);
    }

    pub(super) fn take(&mut self, item: &Item) {
        self.turn(item, usize::wrapping_sub, u64::wrapping_sub);
    }

    fn turn(&mut self, item: &Item, count: fn(usize, usize) -> usize, bytes: fn(u64, u64) -> u64) {
        let kind = if item.is_folder() { &mut self.folders } else { &mut self.files };
        *kind = count(*kind, 1);
        self.bytes = bytes(self.bytes, item.size().unwrap_or(0));
    }
}

/// Whether what `item` holds is still to be found out.
fn is_uncounted(item: &Item) -> bool {
    matches!(item.what, What::File | What::Folder) && item.size().is_none()
}

impl Folder {
    /// The rows `keys` are being deleted for good by the job with the number
    /// `job`, or by one that has none yet. They stay where they are, and
    /// [`deleting`](Folder::deleting) tells of them, until they are gone or
    /// the job ends.
    pub fn begin_deleting(&mut self, job: Option<u64>, keys: impl IntoIterator<Item = Name>) {
        let there = keys.into_iter().filter(|key| self.rows.get(key).is_some());
        self.deleting.extend(there.map(|key| (key, job)));
    }

    /// The job that deletes nothing any more: what it left is a row like
    /// the others.
    pub fn end_deleting(&mut self, job: u64) {
        self.deleting.retain(|_, deleted_by| *deleted_by != Some(job));
    }

    /// The rows `keys` are not being deleted after all: docd did not take
    /// the work.
    pub fn end_deleting_of(&mut self, keys: &[Name]) {
        for key in keys {
            self.deleting.remove(key);
        }
    }

    /// Whether the row `key` is being deleted for good: it is dimmed and
    /// says so.
    #[must_use]
    pub fn is_deleting(&self, key: &str) -> bool {
        self.deleting.contains_key(key)
    }

    /// The job that deletes the row `key`, for its Stop.
    #[must_use]
    pub fn deleted_by(&self, key: &str) -> Option<u64> {
        self.deleting.get(key).copied().flatten()
    }

    /// Takes the rows `keys` out: docd said that they went to the Trash or
    /// to another folder.
    pub fn take_out<T: Component>(&mut self, keys: &[Name], cx: &mut Cx<T>) -> Heard {
        let mut gone = Vec::new();
        for key in keys {
            if self.remove(key) {
                gone.push(Arc::clone(key));
            }
        }
        let turn = self.line.next_turn();
        self.left.extend(gone.iter().map(|key| (Arc::clone(key), turn)));
        // The thread says so if one is there after all.
        self.line.look_at(gone.iter().cloned());
        self.settle(&gone, cx);
        Heard { gone, arrived: None }
    }

    /// Waits for the rows with these names, which docd made: a
    /// [`Heard::arrived`] gives them once all are there, which may be now.
    pub fn expect(&mut self, names: impl IntoIterator<Item = Name>) -> Heard {
        self.expected = names.into_iter().collect();
        let missing = self.expected.iter().filter(|name| self.rows.get(name).is_none());
        self.line.look_at(missing.cloned());
        Heard { gone: Vec::new(), arrived: self.arrived() }
    }

    /// What was expected, if all of it is there.
    fn arrived(&mut self) -> Option<Vec<Name>> {
        let there = !self.expected.is_empty()
            && self.expected.iter().all(|name| self.rows.get(name).is_some());
        there.then(|| std::mem::take(&mut self.expected))
    }

    /// Takes in the rows that changed, as they were seen from the turn
    /// `turn` on.
    pub(super) fn change<T: Component>(
        &mut self,
        turn: u64,
        changes: &[Change],
        heard: &mut Heard,
        cx: &mut Cx<T>,
    ) {
        // What the thread tells from now on was seen in this turn or later.
        self.left.retain(|_, left| *left > turn);
        let many = changes.len() > AT_ONCE;
        let mut moved = Vec::new();
        for change in changes {
            match change {
                Change::Here(item) if self.left.contains_key(&item.key) => {}
                Change::Here(item) if many => drop(self.put(item)),
                Change::Here(item) => {
                    let old = self.put(item);
                    let new = self.rows.get(&item.key).map(|item| self.ranked(item));
                    if old.map(|old| self.ranked(&old)) != new {
                        moved.push(Arc::clone(&item.key));
                    }
                }
                Change::Gone(key) => {
                    if self.remove(key) {
                        moved.push(Arc::clone(key));
                        heard.gone.push(Arc::clone(key));
                    }
                }
            }
        }
        if many {
            self.sort(cx);
        } else {
            self.settle(&moved, cx);
        }
        heard.arrived = self.arrived();
    }

    /// Takes out every row that is not one of `names`.
    pub(super) fn leave_only<T: Component>(
        &mut self,
        names: &HashSet<Name>,
        heard: &mut Heard,
        cx: &mut Cx<T>,
    ) {
        let others = self.rows.iter().filter(|item| !names.contains(&item.key));
        heard.gone = others.map(|item| Arc::clone(&item.key)).collect();
        for key in &heard.gone {
            self.remove(key);
        }
        self.settle(&heard.gone, cx);
    }

    /// Takes in what folders hold.
    pub(super) fn fill_in<T: Component>(&mut self, inside: &[(Name, Inside)], cx: &mut Cx<T>) {
        let mut moved = Vec::new();
        for (key, inside) in inside {
            let Some(item) = self.rows.get(key) else { continue };
            let new = Arc::new(Item { inside: Some(Box::new(*inside)), ..Item::clone(item) });
            let moves = self.ranked(item) != self.ranked(&new);
            self.put(&new);
            if moves {
                moved.push(Arc::clone(key));
            }
        }
        self.settle(&moved, cx);
    }

    /// Puts `item` in place of the row it was, and gives that.
    fn put(&mut self, item: &Arc<Item>) -> Option<Arc<Item>> {
        let old = self.rows.get(&item.key).cloned();
        let item = match &old {
            // What a folder holds is counted by another hand.
            Some(old) if item.inside.is_none() && old.inside.is_some() => {
                Arc::new(Item { inside: old.inside.clone(), ..Item::clone(item) })
            }
            _ => Arc::clone(item),
        };
        self.count_in(&item);
        self.rows.insert(item);
        if let Some(old) = &old {
            self.count_out(old);
        }
        old
    }

    fn remove(&mut self, key: &str) -> bool {
        self.deleting.remove(key);
        let Some(old) = self.rows.remove(key) else { return false };
        self.count_out(&old);
        true
    }

    fn count_in(&mut self, item: &Item) {
        if !self.shows.item(item) {
            self.hidden_count += usize::from(self.shows.only.shows(item));
            return;
        }
        self.count.add(item);
        self.uncounted += usize::from(is_uncounted(item));
    }

    fn count_out(&mut self, item: &Item) {
        if !self.shows.item(item) {
            self.hidden_count -= usize::from(self.shows.only.shows(item));
            return;
        }
        self.count.take(item);
        self.uncounted -= usize::from(is_uncounted(item));
    }

    pub(super) fn count_again(&mut self) {
        (self.count, self.hidden_count, self.uncounted) = (Count::default(), 0, 0);
        let rows = self.rows.clone();
        rows.iter().for_each(|item| self.count_in(item));
    }

    /// What `item` is sorted by; none if it is not shown.
    fn ranked(&self, item: &Item) -> Option<super::Rank> {
        self.shows.item(item).then(|| self.ranking.rank(item))
    }

    /// Brings the rows `keys` to their places.
    fn settle<T: Component>(&mut self, keys: &[Name], cx: &mut Cx<T>) {
        if keys.len() > AT_ONCE {
            return self.sort(cx);
        }
        let (rows, ranking, shows) = (&self.rows, &self.ranking, &self.shows);
        self.sorted.update(keys, |key| {
            let item = rows.get(key).filter(|item| shows.item(item))?;
            Some(ranking.rank(item))
        });
    }

    /// Makes the order of all rows: at once for few, and else on the pool of
    /// threads, with the rows as they stood until it is there.
    pub(super) fn sort<T: Component>(&mut self, cx: &mut Cx<T>) {
        let (rows, ranking) = (self.rows.clone(), self.ranking.clone());
        let shows = self.shows.clone();
        let rank = move |rows: &super::Rows, key: &Name| {
            let item = rows.get(key).filter(|item| shows.item(item))?;
            Some(ranking.rank(item))
        };
        if rows.len() <= AT_ONCE {
            return self.sorted.rebuild(rows.clone().into_keys(), |key| rank(&rows, key));
        }
        let keys = rows.clone().into_keys();
        self.sorted
            .rebuild_later(cx, keys, move |key| rank(&rows, key))
            .latest(("file-kit.sort", self.number));
    }
}
