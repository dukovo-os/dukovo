// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rows by their keys, in a table that is copied in no time.
//!
//! An order of many rows is made on the CPU pool, which needs the rows while
//! the window goes on changing them. The table is in [`SHARDS`] parts that
//! are shared: a copy of it shares them all, and the first change to a part
//! after that copies that part alone, whose rows are shared as well. Of a
//! million rows each part has 4,000.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hash, RandomState};
use std::sync::Arc;

/// How many parts the table has. A power of two.
const SHARDS: usize = 256;

type Shard<K, T> = HashMap<K, Arc<T>, RandomState>;

/// Rows by their keys.
pub(super) struct Table<K, T> {
    shards: Vec<Arc<Shard<K, T>>>,
    hasher: RandomState,
    len: usize,
}

impl<K, T> Clone for Table<K, T> {
    fn clone(&self) -> Table<K, T> {
        Table { shards: self.shards.clone(), hasher: self.hasher.clone(), len: self.len }
    }
}

impl<K, T> Table<K, T> {
    pub(super) fn new() -> Table<K, T> {
        let hasher = RandomState::new();
        let empty = Arc::new(Shard::with_hasher(hasher.clone()));
        Table { shards: vec![empty; SHARDS], hasher, len: 0 }
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }
}

impl<K: Hash + Eq + Clone, T> Table<K, T> {
    /// The part of `key`, by the high bits of its hash: a part's own table
    /// chooses the place in it by the low ones.
    fn shard(&self, key: &K) -> usize {
        (self.hasher.hash_one(key) >> 56) as usize % SHARDS
    }

    pub(super) fn get(&self, key: &K) -> Option<&T> {
        self.shards[self.shard(key)].get(key).map(Arc::as_ref)
    }

    pub(super) fn insert(&mut self, key: K, row: Arc<T>) {
        let shard = self.shard(&key);
        let old = Arc::make_mut(&mut self.shards[shard]).insert(key, row);
        self.len += usize::from(old.is_none());
    }

    pub(super) fn remove(&mut self, key: &K) {
        let shard = self.shard(key);
        // A part that is shared is not copied for nothing.
        if self.shards[shard].contains_key(key) {
            Arc::make_mut(&mut self.shards[shard]).remove(key);
            self.len -= 1;
        }
    }

    /// The keys of all rows, each its own, for a thread to go through.
    pub(super) fn into_keys(self) -> impl Iterator<Item = K> + use<K, T> {
        self.shards.into_iter().flat_map(|shard| shard.keys().cloned().collect::<Vec<_>>())
    }
}
