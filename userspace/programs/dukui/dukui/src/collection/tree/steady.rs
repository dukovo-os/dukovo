// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tree whose rows hold still (`.steady`): each item's children keep the
//! order that the tree showed them in, while the person is busy with them
//! (`collection/steady.rs` says when that is). The walk of the tree
//! (`flatten.rs`) asks here in place of the app, item by item, so what the
//! person expands meanwhile shows at once, in the app's order.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt::Debug;
use std::hash::Hash;

use crate::Keys;
use crate::key::ElementKey;

use super::super::source::Items;
use super::super::steady::Pictures;
use super::children::TreeAnswer;
use super::flatten::Node;

/// The order a tree showed its items in, for the walk that keeps it.
pub(super) struct Shown<'p, K> {
    /// The children of each item that showed them, and the roots.
    children: HashMap<Option<K>, Vec<K>>,
    /// Every item that showed.
    all: HashSet<K>,
    pictures: &'p Pictures,
    /// The items kept that the app no longer has where they were.
    ended: RefCell<HashSet<K>>,
    /// Whether the app has another order than the one kept.
    waits: Cell<bool>,
}

impl<'p, K: Hash + Eq + Clone + Debug + Send + Sync + 'static> Shown<'p, K> {
    /// The order of `rows`, of whose items `pictures` has those described.
    pub(super) fn of(rows: &Keys<Node<K>>, pictures: &'p Pictures) -> Shown<'p, K> {
        let mut children: HashMap<Option<K>, Vec<K>> = HashMap::new();
        let mut above: Vec<&K> = Vec::new();
        for row in rows {
            above.truncate(row.level.saturating_sub(1));
            let parent = above.last().map(|key| (*key).clone());
            children.entry(parent).or_default().push(row.key.clone());
            above.push(&row.key);
        }
        Shown {
            children,
            all: rows.iter().map(|row| row.key.clone()).collect(),
            pictures,
            ended: RefCell::default(),
            waits: Cell::new(false),
        }
    }

    /// The items that stay though the app no longer has them, and whether
    /// the app has another order than the one kept.
    pub(super) fn told(&self) -> (HashSet<K>, bool) {
        (self.ended.take(), self.waits.get())
    }

    /// Whether `key` showed its children, for an item the app no longer has;
    /// none for one that it has.
    pub(super) fn was_open(&self, key: &K) -> Option<bool> {
        let ended = self.ended.borrow().contains(key);
        ended.then(|| self.children.contains_key(&Some(key.clone())))
    }

    /// `now`, the roots, in the order they showed in. Where none of them is
    /// left it is another tree, which shows as it is.
    pub(super) fn roots<'a>(&self, now: Items<'a, K>) -> Items<'a, K> {
        let left = |shown: &Vec<K>| {
            let shown: HashSet<&K> = shown.iter().collect();
            copied(&now).iter().any(|key| shown.contains(key))
        };
        if self.children.get(&None).is_some_and(left) { self.in_order(None, now) } else { now }
    }

    /// What `children` answers for `key`, in the order that the children
    /// showed in: `ask` asks the app, which is not asked of an item it no
    /// longer has.
    pub(super) fn answer<'a>(
        &self,
        key: &K,
        ask: impl FnOnce() -> TreeAnswer<'a, K>,
    ) -> TreeAnswer<'a, K> {
        let nothing = || Items::Shared(Keys::new());
        let answer = if self.ended.borrow().contains(key) { TreeAnswer::Leaf } else { ask() };
        match answer {
            TreeAnswer::Keys(now) => TreeAnswer::Keys(self.in_order(Some(key), now)),
            TreeAnswer::Loading => TreeAnswer::Loading,
            // Its children left it, or left with it.
            TreeAnswer::Leaf => match self.in_order(Some(key), nothing()) {
                Items::Shared(kept) if kept.is_empty() => TreeAnswer::Leaf,
                kept => TreeAnswer::Keys(kept),
            },
        }
    }

    /// `now`, the children of `parent`, in the order they showed in, with
    /// those that left where they were.
    fn in_order<'a>(&self, parent: Option<&K>, now: Items<'a, K>) -> Items<'a, K> {
        let keys = copied(&now);
        let Some(shown) = self.children.get(&parent.cloned()) else {
            // One that shows elsewhere stays there.
            if !keys.iter().any(|key| self.all.contains(key)) {
                return now;
            }
            self.waits.set(true);
            return Items::Shared(keys.into_iter().filter(|key| !self.all.contains(key)).collect());
        };
        if keys == *shown {
            return now;
        }
        self.waits.set(true);
        let have: HashSet<&K> = keys.iter().collect();
        let mut ended = self.ended.borrow_mut();
        let mut stays = |key: &&K| {
            if have.contains(key) {
                return true;
            }
            let pictured = self.pictures.contains_key(&ElementKey::new((*key).clone()));
            if pictured {
                ended.insert((*key).clone());
            }
            pictured
        };
        Items::Shared(shown.iter().filter(|key| stays(key)).cloned().collect())
    }
}

/// The keys of `items`, copied out.
fn copied<K: Clone>(items: &Items<'_, K>) -> Vec<K> {
    match items {
        Items::Borrowed(keys) => keys.to_vec(),
        Items::Shared(keys) => keys.to_vec(),
    }
}
