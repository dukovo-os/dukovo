// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A selection's keys, and the order a sorted view keeps, as a persistent
//! sequence shared rather than copied (sections 9.4 and 13.6 of the design).
//!
//! `Keys` holds its keys in a tree of chunks (`node.rs`). A clone is another
//! reference to the same root, and a change copies only the chunks on the
//! path to it, so two versions that differ by an insert share every other
//! chunk: `Sorted::keys` costs nothing and an insert costs O(log n). What
//! the two versions share is also what lets `changes_since` (`diff.rs`)
//! answer in proportion to the change.
//!
//! # Where to look
//!
//! - A key is missing or in the wrong place after a change: `Node::insert`
//!   and `Node::remove` in `node.rs`; `tests.rs` checks every shape of
//!   tree against a `Vec`.
//! - A list rebuilds all its rows after a change that touched one:
//!   `changes_since` answered `None` (the two lists share no ancestry, as
//!   after a `rebuild`), or the tree changed height.

mod diff;
mod iter;
mod node;
#[cfg(test)]
mod tests;

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub use iter::Iter;
use node::Node;

/// The keys of a selection, or of the items a model's command touched, or
/// of a sorted view: a shared list that clones in constant time and
/// compares by identity first. A control that offers `Delete { notes:
/// self.selection.keys() }` costs nothing per view however many rows are
/// selected, and when a list's `items` returns the same `Keys` as last
/// time, DukUI knows nothing changed without reading them.
///
/// It is made from a `Vec`, an array or an iterator (`[note].into()`,
/// `.collect()`); `Keys::new()` is empty. The keys sit in chunks that a
/// view of the list with one more or one less key shares with it, so a
/// list cannot lend its keys as one slice: it reads by position (`get`),
/// in order (`iter`), or copies them out (`to_vec`).
pub struct Keys<K> {
    root: Arc<Node<K>>,
    len: usize,
    /// Which family of versions this list belongs to: every list made by
    /// changing another is of the other's family, and every list made from
    /// scratch is of one of its own.
    family: u64,
}

impl<K> Keys<K> {
    /// No keys.
    #[must_use]
    pub fn new() -> Keys<K> {
        Keys::of(Arc::new(Node::Leaf(Vec::new())), 0)
    }

    /// A list of the tree `root` of `len` keys, in a family of its own.
    fn of(root: Arc<Node<K>>, len: usize) -> Keys<K> {
        static FAMILIES: AtomicU64 = AtomicU64::new(0);
        Keys { root, len, family: FAMILIES.fetch_add(1, Ordering::Relaxed) }
    }

    /// Whether `self` and `other` are the same shared list, which a view
    /// asks before it compares two lists key by key.
    #[must_use]
    pub fn same_list(&self, other: &Keys<K>) -> bool {
        Arc::ptr_eq(&self.root, &other.root)
    }

    /// How many keys there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether there are no keys.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The key at `index`, in O(log n).
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&K> {
        (index < self.len).then(|| self.root.get(index))
    }

    /// The first key.
    #[must_use]
    pub fn first(&self) -> Option<&K> {
        self.get(0)
    }

    /// The keys in order.
    #[must_use]
    pub fn iter(&self) -> Iter<'_, K> {
        Iter::new(&self.root, self.len)
    }

    /// How many keys come first in a list whose keys `before` holds for up
    /// to some position and for no key after it.
    pub(crate) fn partition_point(&self, before: impl Fn(&K) -> bool) -> usize {
        self.root.partition_point(&before)
    }
}

impl<K: PartialEq> Keys<K> {
    /// Whether `key` is among the keys, found by looking at each: O(n).
    #[must_use]
    pub fn contains(&self, key: &K) -> bool {
        self.iter().any(|held| held == key)
    }
}

impl<K: Clone> Keys<K> {
    /// The keys copied out into a `Vec`.
    #[must_use]
    pub fn to_vec(&self) -> Vec<K> {
        self.iter().cloned().collect()
    }

    /// Puts `key` at `index`, in O(log n); the clones of this list keep
    /// the keys they had.
    ///
    /// # Panics
    ///
    /// If `index` is above the length.
    pub(crate) fn insert(&mut self, index: usize, key: K) {
        assert!(index <= self.len, "inserting at {index} in a list of {}", self.len);
        if let Some(right) = Arc::make_mut(&mut self.root).insert(index, key) {
            let left = Arc::clone(&self.root);
            let children = vec![node::Child::new(left), node::Child::new(Arc::new(right))];
            self.root = Arc::new(Node::Branch(children));
        }
        self.len += 1;
    }

    /// Takes the key at `index` out, in O(log n); the clones of this list
    /// keep the keys they had.
    ///
    /// # Panics
    ///
    /// If `index` is not below the length.
    pub(crate) fn remove(&mut self, index: usize) -> K {
        assert!(index < self.len, "removing at {index} from a list of {}", self.len);
        let key = Arc::make_mut(&mut self.root).remove(index);
        self.len -= 1;
        self.collapse_root();
        key
    }

    /// Replaces a root that holds a single child by that child.
    fn collapse_root(&mut self) {
        while let Node::Branch(children) = &*self.root
            && children.len() == 1
        {
            let only = Arc::clone(&children[0].node);
            self.root = only;
        }
    }

    /// The list of `keys`, in a family of its own.
    fn from_vec(keys: Vec<K>) -> Keys<K> {
        let len = keys.len();
        Keys::of(Arc::new(Node::build(keys)), len)
    }
}

impl<K> Clone for Keys<K> {
    fn clone(&self) -> Keys<K> {
        Keys { root: Arc::clone(&self.root), len: self.len, family: self.family }
    }
}

impl<K> Default for Keys<K> {
    fn default() -> Keys<K> {
        Keys::new()
    }
}

impl<K: PartialEq> PartialEq for Keys<K> {
    fn eq(&self, other: &Keys<K>) -> bool {
        self.same_list(other) || (self.len == other.len && self.iter().eq(other.iter()))
    }
}

impl<K: Eq> Eq for Keys<K> {}

impl<K: Hash> Hash for Keys<K> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.len.hash(state);
        for key in self {
            key.hash(state);
        }
    }
}

impl<K: fmt::Debug> fmt::Debug for Keys<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self).finish()
    }
}

/// Written as a list, so a record that holds a selection is stored and
/// read as one that holds a `Vec`.
impl<K: Serialize> Serialize for Keys<K> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self)
    }
}

impl<'de, K: Clone + Deserialize<'de>> Deserialize<'de> for Keys<K> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Keys<K>, D::Error> {
        Vec::deserialize(deserializer).map(Keys::from_vec)
    }
}

impl<K: Clone> From<Vec<K>> for Keys<K> {
    fn from(keys: Vec<K>) -> Keys<K> {
        Keys::from_vec(keys)
    }
}

impl<K: Clone, const N: usize> From<[K; N]> for Keys<K> {
    fn from(keys: [K; N]) -> Keys<K> {
        Keys::from_vec(Vec::from(keys))
    }
}

impl<K: Clone> FromIterator<K> for Keys<K> {
    fn from_iter<I: IntoIterator<Item = K>>(keys: I) -> Keys<K> {
        Keys::from_vec(keys.into_iter().collect())
    }
}

impl<'a, K> IntoIterator for &'a Keys<K> {
    type Item = &'a K;
    type IntoIter = Iter<'a, K>;

    fn into_iter(self) -> Iter<'a, K> {
        self.iter()
    }
}

impl<K: Clone> IntoIterator for Keys<K> {
    type Item = K;
    type IntoIter = std::vec::IntoIter<K>;

    fn into_iter(self) -> std::vec::IntoIter<K> {
        self.to_vec().into_iter()
    }
}
