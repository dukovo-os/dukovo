// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Sorted<K, S, X>`: the keys of a window's items in the order of a sort
//! key, kept up to date a change at a time (section 13.6 of the design).
//!
//! The order is a `Keys` (`keys/`), a persistent tree, beside a map from
//! each key to the sort key it was placed by (`order.rs`). A change to one
//! item finds the item's old place by its old sort key and its new place by
//! the new one, each in O(log n), and moves it; `keys()` hands out the tree
//! without copying it. `rebuild_later` (`rebuild.rs`) makes a whole new
//! order on the CPU pool, which the `Sorted` reads in place of its own once
//! it has landed.
//!
//! # Where to look
//!
//! - The order is wrong after an `update` that `rebuild` gets right: two
//!   keys with one sort key (a debug build says so), or a `key_of` that
//!   answers differently for one key at different times.
//! - A debug build panics with "does not keep each section's keys
//!   together": the `section_of` function gives one section to keys that
//!   the sort order separates.
//! - A rebuild never shows: its task ended without landing (a `.latest`
//!   rebuild that a newer one replaced, or a `rebuild` or another
//!   `rebuild_later` that came after it forgets it), or the window's view
//!   does not read `keys()` (`rebuild.rs`).

mod order;
mod rebuild;
#[cfg(test)]
mod rebuild_tests;
#[cfg(test)]
mod tests;

use std::borrow::Borrow;
use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;
use std::sync::Arc;

use order::Order;
use rebuild::Pending;
pub use rebuild::Rebuilding;

use crate::Keys;

/// Gives the section a sort key falls in.
type SectionFn<S, X> = Arc<dyn Fn(&S) -> X + Send + Sync>;

/// Keeps the keys of a window's items in order as items change, by a sort key `S` that the app
/// makes from each item.
///
/// `K` is the items' key and `S` any `Ord` value that no two items share.
/// `X` is the key of a section, `()` for a list without sections.
pub struct Sorted<K, S, X = ()> {
    order: Order<K, S, X>,
    section_of: SectionFn<S, X>,
    rebuilding: Option<Pending<K, S, X>>,
    /// The one that runs after that, where that is waited for all the same
    /// (`rebuild_again`).
    next: Option<Pending<K, S, X>>,
}

impl<K, S> Sorted<K, S, ()> {
    /// An empty list without sections, which `rebuild` fills.
    #[must_use]
    pub fn new() -> Sorted<K, S, ()> {
        Sorted::with_sections(|_| ())
    }
}

impl<K, S> Default for Sorted<K, S, ()> {
    fn default() -> Sorted<K, S, ()> {
        Sorted::new()
    }
}

impl<K, S, X> Sorted<K, S, X> {
    /// An empty list whose items fall into sections: `section_of` gives the
    /// key of the section a sort key belongs to. The sort order must keep
    /// the items of a section together, as an order by date keeps each
    /// day's; a debug build checks it.
    ///
    /// `section_of` runs wherever the order is made, the CPU pool included.
    #[must_use]
    pub fn with_sections(section_of: impl Fn(&S) -> X + Send + Sync + 'static) -> Sorted<K, S, X> {
        let section_of = Arc::new(section_of);
        Sorted { order: Order::new(), section_of, rebuilding: None, next: None }
    }

    /// The keys in order, shared, not copied: a list of the same `Sorted`
    /// asked again after a change gives `changes_since` what moved.
    #[must_use]
    pub fn keys(&self) -> Keys<K> {
        self.shown().keys.clone()
    }

    /// Each section's key with how many keys it holds, in order. A list
    /// without sections is one section holding every key.
    #[must_use]
    pub fn sections(&self) -> &[(X, usize)] {
        &self.shown().sections
    }

    /// How many keys the order holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.shown().keys.len()
    }

    /// Whether the order holds no key.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shown().keys.is_empty()
    }

    /// The key at `index`.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&K> {
        self.shown().keys.get(index)
    }

    /// The order the reads show: the one a `rebuild_later` landed, once it
    /// has, and else the one kept.
    fn shown(&self) -> &Order<K, S, X> {
        self.pending().find_map(Pending::landed).unwrap_or(&self.order)
    }

    /// The rebuilds that are waited for, the newest first.
    fn pending(&self) -> impl Iterator<Item = &Pending<K, S, X>> {
        self.next.iter().chain(&self.rebuilding)
    }

    /// Stops waiting for every rebuild.
    fn forget_pending(&mut self) {
        self.pending().for_each(Pending::supersede);
        (self.rebuilding, self.next) = (None, None);
    }

    /// Keeps the order a `rebuild_later` landed as the order, before a
    /// change that is made to it.
    fn adopt(&mut self) {
        let has_landed = |pending: &mut Pending<K, S, X>| pending.landed().is_some();
        if let Some(newest) = self.next.take_if(has_landed) {
            // One before it that has not landed by then never does.
            self.rebuilding = None;
            self.order = newest.into_landed();
        } else if let Some(pending) = self.rebuilding.take_if(has_landed) {
            self.order = pending.into_landed();
            self.rebuilding = self.next.take();
        }
    }
}

impl<K: Hash + Eq + Clone, S: Ord, X: PartialEq> Sorted<K, S, X> {
    /// Makes the order from every key of `keys` that `key_of` gives a sort
    /// key, and drops the rest, in O(n log n). It is for a first load or a
    /// small list; `rebuild_later` is for many rows. A rebuild that is
    /// still running is forgotten.
    pub fn rebuild(
        &mut self,
        keys: impl IntoIterator<Item = impl Borrow<K>>,
        key_of: impl Fn(&K) -> Option<S>,
    ) {
        let keys = keys.into_iter().map(|key| key.borrow().clone());
        self.order = Order::build(keys, &key_of, &*self.section_of);
        self.forget_pending();
    }

    /// Asks `key_of` again for each key of `keys`, and moves, adds or
    /// removes it, in O(log n) for each. A key `key_of` answers `None`
    /// for leaves the order.
    ///
    /// While a `rebuild_later` runs, `key_of` answers for the order that is
    /// to land, and its answers apply to that one. In the order shown until
    /// then a key that is new stands at the end of its section, and one
    /// whose sort key is another stays where it is.
    pub fn update(
        &mut self,
        keys: impl IntoIterator<Item = impl Borrow<K>>,
        key_of: impl Fn(&K) -> Option<S>,
    ) where
        S: Clone,
    {
        self.adopt();
        for key in keys {
            let key = key.borrow();
            let new = key_of(key);
            self.pending().for_each(|pending| pending.answer(key, new.clone()));
            if self.rebuilding.is_some() {
                self.order.follow(key, new, &*self.section_of);
            } else {
                self.order.apply(key, new, &*self.section_of);
            }
        }
    }

    /// The position of `key`, or `None` when it is not in the order.
    #[must_use]
    pub fn position(&self, key: &K) -> Option<usize> {
        self.shown().position(key)
    }
}

impl<K, S, X> fmt::Debug for Sorted<K, S, X> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sorted")
            .field("len", &self.len())
            .field("sections", &self.shown().sections.len())
            .field("rebuilding", &self.rebuilding.is_some())
            .finish_non_exhaustive()
    }
}

/// The answers `update` gave while a rebuild ran, by key: only the last of
/// a key counts.
type Answers<K, S> = HashMap<K, Option<S>>;
