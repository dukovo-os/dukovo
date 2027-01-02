// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The items a chart reads: [`Rows`], a shared list that a clone costs
//! nothing of and that tells at once whether it is the list it was, and
//! [`Data`], what a mark takes them from (section 13.5 of the design).
//!
//! A chart that keeps the marks of an older list has been given the same
//! `Rows`: only `make_mut` and a new list change its number.

use std::any::TypeId;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::lane::{Gather, Lane, Source};
use crate::log;

/// How many items of a borrowed slice are mapped in a view without a word
/// about it: what the UI thread does in well under a frame.
const MOST_BORROWED: usize = 5000;

/// The number of a list no other has.
fn next_number() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed)
}

/// Holds a list of items that a chart draws, shared and unchanging: a clone
/// costs nothing, and two that are clones of one list compare as equal
/// without a look at the items.
///
/// ```
/// use dukui::chart::Rows;
///
/// let mut days: Rows<u32> = Rows::from(vec![120, 340]);
/// let shown = days.clone();
/// assert_eq!(days, shown);
/// days.make_mut().push(210);
/// assert_eq!((days.len(), shown.len()), (3, 2));
/// ```
pub struct Rows<T> {
    items: Arc<Vec<T>>,
    /// Differs from that of every list with other items.
    number: u64,
}

impl<T> Rows<T> {
    /// The items to change. They are copied only when another holder still
    /// shares them, and the list is another one from here on, so a chart
    /// reads it again.
    pub fn make_mut(&mut self) -> &mut Vec<T>
    where
        T: Clone,
    {
        self.number = next_number();
        Arc::make_mut(&mut self.items)
    }
}

impl<T> From<Vec<T>> for Rows<T> {
    fn from(items: Vec<T>) -> Rows<T> {
        Rows { items: Arc::new(items), number: next_number() }
    }
}

impl<T> FromIterator<T> for Rows<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Rows<T> {
        Rows::from(items.into_iter().collect::<Vec<T>>())
    }
}

impl<T> Default for Rows<T> {
    fn default() -> Rows<T> {
        Rows::from(Vec::new())
    }
}

impl<T> Deref for Rows<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.items
    }
}

impl<T> Clone for Rows<T> {
    fn clone(&self) -> Rows<T> {
        Rows { items: Arc::clone(&self.items), number: self.number }
    }
}

impl<T: PartialEq> PartialEq for Rows<T> {
    fn eq(&self, other: &Rows<T>) -> bool {
        self.number == other.number || self.items == other.items
    }
}

impl<T: fmt::Debug> fmt::Debug for Rows<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(self.iter()).finish()
    }
}

/// What a mark reads its items from: a [`Rows`], which is mapped when it is
/// another list than before, away from the UI thread when it is long, or a
/// borrowed slice, `Vec` or array, which is mapped in every view.
#[diagnostic::on_unimplemented(
    message = "a chart's mark cannot read its items from `{Self}`",
    note = "give it a `&Rows<T>`, whose items are `Send + Sync`, or a borrowed slice, `Vec` or array"
)]
pub trait Data: Copy + sealed::Read {}

pub mod sealed {
    use super::{Gather, Lane, Source};

    /// How a mark reads its items, which only the types of this module do.
    pub trait Read {
        /// One item.
        type Item;

        /// How many items there are.
        fn count(self) -> usize;

        /// What `read` gives for each item, as a lane.
        fn lane<V: Gather, F>(self, read: F) -> Lane<V::Into>
        where
            F: Fn(&Self::Item) -> V + Send + Sync + 'static;

        /// What `read` gives for the item at a place, asked for later.
        fn at<V, F>(self, read: F) -> Source<V>
        where
            V: Clone + Send + Sync + 'static,
            F: Fn(&Self::Item) -> V + Send + Sync + 'static;
    }
}

/// Stops the build of a function over a [`Rows`] that captures: it runs
/// later, on another thread, and is told from others by its type alone, so
/// what it captured could change unseen.
const fn captures_nothing<F>() {
    assert!(
        size_of::<F>() == 0,
        "a function of a mark over `Rows` must capture nothing: put what it reads into the \
         items, or give the mark a borrowed slice"
    );
}

impl<T: Send + Sync + 'static> Data for &Rows<T> {}

impl<T: Send + Sync + 'static> sealed::Read for &Rows<T> {
    type Item = T;

    fn count(self) -> usize {
        self.len()
    }

    fn lane<V: Gather, F>(self, read: F) -> Lane<V::Into>
    where
        F: Fn(&T) -> V + Send + Sync + 'static,
    {
        const { captures_nothing::<F>() };
        let items = Arc::clone(&self.items);
        let gather = move || V::gather(items.iter().map(&read));
        Lane::later((self.number, TypeId::of::<F>()), Arc::new(gather))
    }

    fn at<V, F>(self, read: F) -> Source<V>
    where
        V: Clone + Send + Sync + 'static,
        F: Fn(&T) -> V + Send + Sync + 'static,
    {
        const { captures_nothing::<F>() };
        let items = Arc::clone(&self.items);
        let key = (self.number, TypeId::of::<F>());
        Source::Later { key, read: Arc::new(move |place| items.get(place).map(&read)) }
    }
}

/// Reads a borrowed slice, and the types that are one.
macro_rules! borrowed {
    ($([$($bounds:tt)*] $kind:ty),*) => {$(
        impl<$($bounds)*> Data for &$kind {}

        impl<$($bounds)*> sealed::Read for &$kind {
            type Item = T;

            fn count(self) -> usize {
                self.len()
            }

            fn lane<V: Gather, F>(self, read: F) -> Lane<V::Into>
            where
                F: Fn(&T) -> V + Send + Sync + 'static,
            {
                if self.len() > MOST_BORROWED {
                    log::debug(format_args!(
                        "a chart reads {} items of a borrowed slice in every view: hold them in \
                         a `Rows`, which it reads once",
                        self.len()
                    ));
                }
                Lane::now(V::gather(self.iter().map(read)))
            }

            fn at<V, F>(self, read: F) -> Source<V>
            where
                V: Clone + Send + Sync + 'static,
                F: Fn(&T) -> V + Send + Sync + 'static,
            {
                Source::Now(Arc::new(self.iter().map(read).collect()))
            }
        }
    )*};
}

borrowed!([T] [T], [T] Vec<T>, [T, const N: usize] [T; N]);
