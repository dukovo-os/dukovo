// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lanes: what a mark's functions give for its items, as columns of plain
//! values.
//!
//! A lane over a [`Rows`](super::Rows) is gathered when it is first read,
//! on the thread that reads it, and once: a later view's lane of the same
//! list and the same function takes the columns over (`Lane::same_as`), so
//! a change of a chart's title maps nothing.

use std::any::TypeId;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use super::place::{Category, CategoryKey, Counts, Place, Placing};
use crate::format;
use crate::style::DataColor;

/// What gathers the values of all items into columns.
pub trait Gather: Sized {
    /// The columns.
    type Into: Send + Sync + 'static;

    /// The columns of `values`.
    fn gather(values: impl ExactSizeIterator<Item = Self>) -> Self::Into;
}

/// A list's number and a function's type, which together name a lane.
type Key = (u64, TypeId);

/// The columns of a function over a mark's items.
pub enum Lane<L> {
    /// Of a borrowed slice, gathered already.
    Now(Arc<L>),
    /// Of a `Rows`, gathered when they are first read.
    Later {
        /// What names it.
        key: Key,
        /// The columns, once they are gathered.
        made: Arc<OnceLock<Arc<L>>>,
        /// What gathers them.
        gather: Arc<dyn Fn() -> L + Send + Sync>,
    },
}

impl<L> Clone for Lane<L> {
    fn clone(&self) -> Lane<L> {
        match self {
            Lane::Now(lane) => Lane::Now(Arc::clone(lane)),
            Lane::Later { key, made, gather } => {
                Lane::Later { key: *key, made: Arc::clone(made), gather: Arc::clone(gather) }
            }
        }
    }
}

impl<L> Lane<L> {
    pub(super) fn now(lane: L) -> Lane<L> {
        Lane::Now(Arc::new(lane))
    }

    pub(super) fn later(key: Key, gather: Arc<dyn Fn() -> L + Send + Sync>) -> Lane<L> {
        Lane::Later { key, made: Arc::default(), gather }
    }

    /// The columns, gathered now if they are not yet.
    pub(super) fn read(&self) -> Arc<L> {
        match self {
            Lane::Now(lane) => Arc::clone(lane),
            Lane::Later { made, gather, .. } => Arc::clone(made.get_or_init(|| Arc::new(gather()))),
        }
    }

    /// Whether it has what `before`, an earlier view's, has. One of the same
    /// list and function takes over what the other gathered.
    pub(super) fn same_as(&mut self, before: &Lane<L>) -> bool
    where
        L: PartialEq,
    {
        match (self, before) {
            (Lane::Now(one), Lane::Now(other)) => {
                let same = one == other;
                if same {
                    *one = Arc::clone(other);
                }
                same
            }
            (Lane::Later { key, made, .. }, Lane::Later { key: other, made: theirs, .. }) => {
                let same = key == other;
                if same {
                    *made = Arc::clone(theirs);
                }
                same
            }
            _ => false,
        }
    }
}

/// A function's value for one item at a time, for what only the few items in
/// view are asked for: their words, the x that goes back to the app.
pub enum Source<V> {
    /// Of a borrowed slice: the value of each item.
    Now(Arc<Vec<V>>),
    /// Of a `Rows`, whose items are read as they are asked for.
    Later {
        /// What names it.
        key: Key,
        /// What reads the item at a place.
        read: Arc<dyn Fn(usize) -> Option<V> + Send + Sync>,
    },
}

impl<V> Clone for Source<V> {
    fn clone(&self) -> Source<V> {
        match self {
            Source::Now(values) => Source::Now(Arc::clone(values)),
            Source::Later { key, read } => Source::Later { key: *key, read: Arc::clone(read) },
        }
    }
}

impl<V: Clone> Source<V> {
    /// The value for the item at `place`; none past the last.
    pub(super) fn at(&self, place: usize) -> Option<V> {
        match self {
            Source::Now(values) => values.get(place).cloned(),
            Source::Later { read, .. } => read(place),
        }
    }
}

impl<V: PartialEq> PartialEq for Source<V> {
    fn eq(&self, other: &Source<V>) -> bool {
        match (self, other) {
            (Source::Now(one), Source::Now(other)) => one == other,
            (Source::Later { key, .. }, Source::Later { key: other, .. }) => key == other,
            _ => false,
        }
    }
}

/// Whether two columns hold the same numbers, "no reading" among them.
fn same_numbers(one: &[f64], other: &[f64]) -> bool {
    one.len() == other.len()
        && one.iter().zip(other).all(|(one, other)| one.to_bits() == other.to_bits())
}

/// Where the items are in one direction.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// What the numbers count.
    pub(super) counts: Counts,
    /// Where each item is, or begins; NaN for no reading.
    pub(super) at: Vec<f64>,
    /// Where each ends, when the items give ranges.
    pub(super) end: Option<Vec<f64>>,
    /// The categories that the numbers are places among.
    pub(super) categories: Vec<Category>,
}

impl PartialEq for Places {
    fn eq(&self, other: &Places) -> bool {
        let ends = match (&self.end, &other.end) {
            (Some(one), Some(other)) => same_numbers(one, other),
            (None, None) => true,
            _ => false,
        };
        self.counts == other.counts
            && ends
            && same_numbers(&self.at, &other.at)
            && self.categories == other.categories
    }
}

/// The categories met so far, numbered in the order they came.
#[derive(Default)]
pub(super) struct Numbering {
    known: HashMap<CategoryKey, u32>,
    pub(super) met: Vec<Category>,
}

impl Numbering {
    pub(super) fn number(&mut self, category: Category) -> u32 {
        // Fewer than 2^32 categories: each took memory of its own.
        let next = self.met.len() as u32;
        *self.known.entry(category.key.clone()).or_insert_with(|| {
            self.met.push(category);
            next
        })
    }
}

/// Gathers one direction's places.
struct PlacesOf {
    places: Places,
    numbering: Numbering,
}

impl PlacesOf {
    fn new<P: Place>(items: usize) -> PlacesOf {
        let places =
            Places { counts: P::COUNTS, at: Vec::with_capacity(items), ..Places::default() };
        PlacesOf { places, numbering: Numbering::default() }
    }

    fn number<P: Place>(&mut self, place: &P) -> f64 {
        match place.category() {
            Some(category) => f64::from(self.numbering.number(category)),
            None => {
                let number = place.number();
                if number.is_finite() { number } else { f64::NAN }
            }
        }
    }

    fn push<P: Placing>(&mut self, given: P) {
        let (at, end) = match given.span() {
            Some((at, end)) => (self.number(&at), end.map(|end| self.number(&end))),
            None => (f64::NAN, None),
        };
        if let Some(end) = end {
            let before = &self.places.at;
            // The items before the first range are where they begin.
            self.places.end.get_or_insert_with(|| before.clone()).push(end);
        } else if let Some(ends) = &mut self.places.end {
            ends.push(at);
        }
        self.places.at.push(at);
    }

    fn done(mut self) -> Places {
        self.places.categories = self.numbering.met;
        self.places
    }
}

/// Where the items are: across, and up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Points {
    pub(super) x: Places,
    pub(super) y: Places,
}

impl<X: Placing, Y: Placing> Gather for (X, Y) {
    type Into = Points;

    fn gather(values: impl ExactSizeIterator<Item = (X, Y)>) -> Points {
        let mut x = PlacesOf::new::<X::Place>(values.len());
        let mut y = PlacesOf::new::<Y::Place>(values.len());
        for (across, up) in values {
            x.push(across);
            y.push(up);
        }
        Points { x: x.done(), y: y.done() }
    }
}

/// Which series each item is of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Split {
    /// The place of each item's series among `series`.
    pub(super) of: Vec<u32>,
    /// The series, in the order they came.
    pub(super) series: Vec<Category>,
}

/// The key an item gives for its series.
pub struct SeriesKey<K>(pub(super) K);

impl<K: Place> Gather for SeriesKey<K> {
    type Into = Split;

    fn gather(values: impl ExactSizeIterator<Item = SeriesKey<K>>) -> Split {
        let mut numbering = Numbering::default();
        let of = values
            .map(|SeriesKey(key)| {
                let category = key.category().unwrap_or_else(|| {
                    // A number names a series as it reads: a year, a rack.
                    let number = key.number();
                    let words = format::number(number);
                    Category { key: CategoryKey::Words(number.to_string()), words }
                });
                numbering.number(category)
            })
            .collect();
        Split { of, series: numbering.met }
    }
}

/// A number for each item: how large, how much or how far out it is.
#[derive(Clone, Debug, Default)]
pub struct Amounts(pub(super) Vec<f64>);

impl PartialEq for Amounts {
    fn eq(&self, other: &Amounts) -> bool {
        same_numbers(&self.0, &other.0)
    }
}

impl Gather for f64 {
    type Into = Amounts;

    fn gather(values: impl ExactSizeIterator<Item = f64>) -> Amounts {
        Amounts(values.map(|value| if value.is_finite() { value } else { f64::NAN }).collect())
    }
}

/// The color each item has from the person's data.
impl Gather for DataColor {
    type Into = Vec<DataColor>;

    fn gather(values: impl ExactSizeIterator<Item = DataColor>) -> Vec<DataColor> {
        values.collect()
    }
}
