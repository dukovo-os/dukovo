// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of a folder by their keys, in a table that is copied in no time.
//!
//! An order for a large folder is made on DukUI's pool of threads, which
//! needs the rows while the window goes on changing them. The table is in
//! [`SHARDS`] parts that are shared: a copy of it shares them all, and the
//! first change to a part after that copies that part alone. A folder of a
//! million files has 4,000 rows in each, which copy in the time of a few
//! dozen of the window's own steps.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;

use super::Item;
use crate::names::Name;

/// How many parts the table has. A power of two.
const SHARDS: usize = 256;

type Shard = HashMap<Name, Arc<Item>, RandomState>;

/// The rows of a folder.
#[derive(Clone, Debug)]
pub(crate) struct Rows {
    shards: Vec<Arc<Shard>>,
    hasher: RandomState,
    len: usize,
}

impl Rows {
    pub(crate) fn new() -> Rows {
        let hasher = RandomState::new();
        let empty = Arc::new(Shard::with_hasher(hasher.clone()));
        Rows { shards: vec![empty; SHARDS], hasher, len: 0 }
    }

    fn shard(&self, key: &str) -> usize {
        // The table's low bits choose the place in a part, so the part is
        // chosen by the high ones.
        (self.hasher.hash_one(key) >> 56) as usize % SHARDS
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Arc<Item>> {
        self.shards[self.shard(key)].get(key)
    }

    /// Puts `item` in, and gives the one with its key that was there.
    pub(crate) fn insert(&mut self, item: Arc<Item>) -> Option<Arc<Item>> {
        let shard = self.shard(&item.key);
        let old = Arc::make_mut(&mut self.shards[shard]).insert(Arc::clone(&item.key), item);
        self.len += usize::from(old.is_none());
        old
    }

    pub(crate) fn remove(&mut self, key: &str) -> Option<Arc<Item>> {
        let shard = self.shard(key);
        if !self.shards[shard].contains_key(key) {
            // A part that is shared is not copied for nothing.
            return None;
        }
        let old = Arc::make_mut(&mut self.shards[shard]).remove(key);
        self.len -= usize::from(old.is_some());
        old
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Arc<Item>> {
        self.shards.iter().flat_map(|shard| shard.values())
    }

    /// The keys of all rows, each its own, for a thread to go through.
    pub(crate) fn into_keys(self) -> impl Iterator<Item = Name> + Send + 'static {
        self.shards.into_iter().flat_map(|shard| shard.keys().cloned().collect::<Vec<_>>())
    }
}
