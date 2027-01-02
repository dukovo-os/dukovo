// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Feed<K, T, S, X>`: the rows a task or a thread tells of, by their keys
//! and in the order of a sort key; and `Changes`, what it tells.
//!
//! A `Sorted` keeps the keys in order. The rows are in a table that a sort
//! on the CPU pool shares with the window (`table.rs`), so that the window
//! goes on taking changes while a new order of all of them is made.

mod table;
#[cfg(all(test, feature = "testing"))]
mod tests;

use std::fmt;
use std::hash::Hash;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use table::Table;

use crate::{Component, Cx, Keys, Sorted};

/// The most changed rows that are put in their places at once. More are
/// sorted on the pool, and are in their places a moment later.
const AT_ONCE: usize = 1_000;

/// Counts the feeds, for a number that no two have.
static MADE: AtomicU64 = AtomicU64::new(0);

/// Gives the sort key of a row, none for one that is not shown.
type OrderFn<K, T, S> = Arc<dyn Fn(&K, &T) -> Option<S> + Send + Sync>;

/// The rows that a task or a thread of the app tells of as it finds them, in the order of a sort key
/// `S`: the files of a large folder, the programs that run, what a search finds.
///
/// The thread puts what changed into a [`Changes`] and sends it in a command, by
/// [`cx.sender()`](Cx::sender) or as a task's report. The component gives it to [`Feed::take`],
/// which costs what changed and not what is there. A list shows [`Feed::keys`] and asks
/// [`Feed::get`] for the row of each.
///
/// `X` is the key of a section, `()` for a feed without sections.
pub struct Feed<K, T, S, X = ()> {
    rows: Table<K, T>,
    sorted: Sorted<K, S, X>,
    order: OrderFn<K, T, S>,
    number: u64,
}

/// What a thread tells a [`Feed`]: rows that are new or are another now, and rows that are gone.
///
/// It is told once: a copy, as a command has, is the same changes, and other changes are others
/// though they say the same.
pub struct Changes<K, T> {
    rows: Arc<Vec<Change<K, T>>>,
}

/// The key of a row, and what it is now unless it is gone.
type Change<K, T> = (K, Option<Arc<T>>);

impl<K, T> Clone for Changes<K, T> {
    fn clone(&self) -> Changes<K, T> {
        Changes { rows: Arc::clone(&self.rows) }
    }
}

impl<K, T> PartialEq for Changes<K, T> {
    fn eq(&self, other: &Changes<K, T>) -> bool {
        Arc::ptr_eq(&self.rows, &other.rows)
    }
}

/// The changes in order, for a recording of the command that carries them.
impl<K: Serialize, T: Serialize> Serialize for Changes<K, T> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(self.rows.iter().map(|(key, row)| (key, row.as_deref())))
    }
}

impl<'de, K: Deserialize<'de>, T: Deserialize<'de>> Deserialize<'de> for Changes<K, T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Changes<K, T>, D::Error> {
        let rows = Vec::<(K, Option<T>)>::deserialize(from)?.into_iter();
        let rows = rows.map(|(key, row)| (key, row.map(Arc::new)));
        Ok(Changes { rows: Arc::new(rows.collect()) })
    }
}

impl<K, T> Changes<K, T> {
    /// No change yet.
    #[must_use]
    pub fn new() -> Changes<K, T> {
        Changes { rows: Arc::default() }
    }

    /// Says that the row of `key` is `row` now, whether it was there or not.
    pub fn put(&mut self, key: K, row: T)
    where
        K: Clone,
    {
        Arc::make_mut(&mut self.rows).push((key, Some(Arc::new(row))));
    }

    /// Says that the row of `key` is gone.
    pub fn remove(&mut self, key: K)
    where
        K: Clone,
    {
        Arc::make_mut(&mut self.rows).push((key, None));
    }

    /// How many changes there are. A thread sends them when they are enough, or when some time went
    /// by, and not one at a time.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

impl<K, T> Default for Changes<K, T> {
    fn default() -> Changes<K, T> {
        Changes::new()
    }
}

impl<K, T> FromIterator<(K, T)> for Changes<K, T> {
    /// A change that puts each of `rows`.
    fn from_iter<I: IntoIterator<Item = (K, T)>>(rows: I) -> Changes<K, T> {
        let rows = rows.into_iter().map(|(key, row)| (key, Some(Arc::new(row))));
        Changes { rows: Arc::new(rows.collect()) }
    }
}

impl<K, T> fmt::Debug for Changes<K, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Changes({})", self.rows.len())
    }
}

impl<K, T, S, X> fmt::Debug for Feed<K, T, S, X> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Feed")
            .field("rows", &self.rows.len())
            .field("order", &self.sorted)
            .finish_non_exhaustive()
    }
}

impl<K, T, S> Feed<K, T, S, ()>
where
    K: Hash + Eq + Clone,
{
    /// A feed without rows. `order` gives the sort key of a row, which no two share, and `None` for
    /// a row that is not to be shown. It runs on the CPU pool too.
    #[must_use]
    pub fn new(order: impl Fn(&K, &T) -> Option<S> + Send + Sync + 'static) -> Feed<K, T, S, ()> {
        Feed::with_sections(order, |_| ())
    }
}

impl<K, T, S, X> Feed<K, T, S, X>
where
    K: Hash + Eq + Clone,
{
    /// A feed whose rows fall into sections: `section_of` gives the key of the section of a sort
    /// key, as [`Sorted::with_sections`] takes it.
    #[must_use]
    pub fn with_sections(
        order: impl Fn(&K, &T) -> Option<S> + Send + Sync + 'static,
        section_of: impl Fn(&S) -> X + Send + Sync + 'static,
    ) -> Feed<K, T, S, X> {
        Feed {
            rows: Table::new(),
            sorted: Sorted::with_sections(section_of),
            order: Arc::new(order),
            number: MADE.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// The keys of the rows that are shown, in order, for a list's `items`.
    #[must_use]
    pub fn keys(&self) -> Keys<K> {
        self.sorted.keys()
    }

    /// Each section's key with how many rows it shows, in order.
    #[must_use]
    pub fn sections(&self) -> &[(X, usize)] {
        self.sorted.sections()
    }

    /// The row of `key`, shown or not.
    #[must_use]
    pub fn get(&self, key: &K) -> Option<&T> {
        self.rows.get(key)
    }

    /// How many rows there are, with those that are not shown.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there is no row.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.len() == 0
    }
}

impl<K, T, S, X> Feed<K, T, S, X>
where
    K: Hash + Eq + Clone + Send + Sync + 'static,
    T: Send + Sync + 'static,
    S: Ord + Clone + Send + Sync + 'static,
    X: PartialEq + Send + Sync + 'static,
{
    /// Takes what the thread told, in the order it was told. A few rows are in their places at once.
    /// More than a thousand are sorted on the CPU pool, and until that is done the ones that were
    /// there keep the places they had.
    pub fn take<C: Component>(&mut self, changes: &Changes<K, T>, cx: &mut Cx<C>) {
        let many = changes.rows.len() > AT_ONCE;
        let mut placed = Vec::new();
        for (key, row) in &*changes.rows {
            // A row that is gone leaves the order at once, so that each key
            // that is shown has a row.
            if !many || row.is_none() {
                placed.push(key.clone());
            }
            match row {
                Some(row) => self.rows.insert(key.clone(), Arc::clone(row)),
                None => self.rows.remove(key),
            }
        }
        let (rows, order) = (&self.rows, &self.order);
        self.sorted.update(placed, |key| order(key, rows.get(key)?));
        if many {
            self.sort(false, cx);
        }
    }

    /// Sorts by `order` from now on, as after a click on a column's header, or as another filter
    /// shows other rows.
    pub fn sort_by<C: Component>(
        &mut self,
        order: impl Fn(&K, &T) -> Option<S> + Send + Sync + 'static,
        cx: &mut Cx<C>,
    ) {
        self.order = Arc::new(order);
        self.sort(true, cx);
    }

    /// Makes the order of all rows: at once for few, and else on the pool,
    /// with the rows as they stand now. Unless the order is `another`, one
    /// that is being made shows until this one is.
    fn sort<C: Component>(&mut self, another: bool, cx: &mut Cx<C>) {
        let (rows, order) = (self.rows.clone(), Arc::clone(&self.order));
        let keys = self.rows.clone().into_keys();
        let key_of = move |key: &K| order(key, rows.get(key)?);
        if self.rows.len() <= AT_ONCE {
            self.sorted.rebuild(keys, key_of);
        } else {
            let sorting = if another {
                self.sorted.rebuild_later(cx, keys, key_of)
            } else {
                self.sorted.rebuild_again(cx, keys, key_of)
            };
            sorting.latest(("dukui.feed", self.number));
        }
    }

    /// Forgets every row, as the thread is to tell of others.
    pub fn clear(&mut self) {
        self.rows = Table::new();
        self.sorted.rebuild(std::iter::empty::<K>(), |_| None);
    }
}
