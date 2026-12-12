// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The parallel iterator traits and the cutting of a loop into pieces.
//!
//! A parallel iterator is a function from a range of the input's positions
//! to a sequential iterator ([`ParallelIterator::piece`]). Sources make the
//! first such function, adapters wrap it, and consumers call it once for
//! each piece and combine what the pieces give.

use std::iter::Sum;
use std::ops::Range;

use super::adapters::{Enumerate, Filter, FilterMap, FlatMapIter, Map, WithMinLen, Zip};
use crate::pool;

/// A loop has at most this many pieces, whatever the number of workers.
const MOST_PIECES: usize = 256;

/// The length of a loop's pieces: by the input's length alone, so a small
/// loop of heavy items has one item for each piece and a large one has
/// `MOST_PIECES` pieces.
fn piece_len(input_len: usize, smallest: usize) -> usize {
    input_len.div_ceil(MOST_PIECES).max(smallest).max(1)
}

/// Cuts `input`'s positions into pieces, runs `per_piece` on the sequential
/// iterator of each, and returns its results in piece order.
///
/// The pieces run on the calling thread and on the CPU pool's helpers, at
/// the priority of the work the calling thread runs.
pub(crate) fn run_pieces<I, R>(
    input: &I,
    per_piece: &(dyn Fn(&mut dyn Iterator<Item = I::Item>) -> R + Sync),
) -> Vec<R>
where
    I: ParallelIterator,
    R: Send,
{
    let input_len = input.input_len();
    if input_len == 0 {
        return Vec::new();
    }
    let each = piece_len(input_len, input.smallest_piece());
    let pieces = input_len.div_ceil(each);
    let helpers = pool::workers().saturating_sub(1);
    pool::run_loop(pool::priority(), pieces, helpers, &|piece| {
        let range = piece * each..((piece + 1) * each).min(input_len);
        per_piece(&mut input.piece(range))
    })
}

/// Keeps [`ParallelIterator`] to DukUI's own sources and adapters, whose
/// pieces the loop's determinism rests on.
pub(crate) mod sealed {
    /// A type that is one of DukUI's parallel iterators.
    pub trait Sealed {}
}

/// A loop over items that run on the CPU pool's threads.
///
/// Only DukUI's sources and adapters are parallel iterators: the trait is
/// sealed. Its methods are the loop's adapters and consumers.
pub trait ParallelIterator: sealed::Sealed + Sized + Sync {
    /// What the loop gives for each item.
    type Item: Send;

    /// The number of positions in the loop's input. A `filter` keeps its
    /// input's positions, and a `flat_map_iter` too, though they give more
    /// or fewer items for them.
    #[doc(hidden)]
    fn input_len(&self) -> usize;

    /// The fewest positions in a piece, set by `with_min_len`.
    #[doc(hidden)]
    fn smallest_piece(&self) -> usize {
        1
    }

    /// The items for the positions in `range`, in order. A piece is asked
    /// for once; a source that gives away what it owns gives it once.
    #[doc(hidden)]
    fn piece(&self, range: Range<usize>) -> impl Iterator<Item = Self::Item>;

    /// Gives `op` of each item.
    fn map<R, F>(self, op: F) -> Map<Self, F>
    where
        R: Send,
        F: Fn(Self::Item) -> R + Sync,
    {
        Map { input: self, op }
    }

    /// Keeps the items that `keep` accepts.
    fn filter<F>(self, keep: F) -> Filter<Self, F>
    where
        F: Fn(&Self::Item) -> bool + Sync,
    {
        Filter { input: self, keep }
    }

    /// Gives the `Some` results of `op`.
    fn filter_map<R, F>(self, op: F) -> FilterMap<Self, F>
    where
        R: Send,
        F: Fn(Self::Item) -> Option<R> + Sync,
    {
        FilterMap { input: self, op }
    }

    /// Gives every item of the sequential iterator that `op` makes of an
    /// item, in order.
    fn flat_map_iter<U, F>(self, op: F) -> FlatMapIter<Self, F>
    where
        U: IntoIterator,
        U::Item: Send,
        F: Fn(Self::Item) -> U + Sync,
    {
        FlatMapIter { input: self, op }
    }

    /// Makes each piece at least `smallest` positions long, so a loop of
    /// many cheap items does not pay for 256 pieces.
    fn with_min_len(self, smallest: usize) -> WithMinLen<Self> {
        WithMinLen { input: self, smallest }
    }

    /// Runs `op` on each item.
    fn for_each<F>(self, op: F)
    where
        F: Fn(Self::Item) + Sync,
    {
        run_pieces(&self, &|items| items.for_each(&op));
    }

    /// Collects the items, in order, into a `Vec`, a map or anything that is
    /// `FromIterator`. The pieces are gathered in parallel and joined by one
    /// thread.
    fn collect<C>(self) -> C
    where
        C: FromIterator<Self::Item>,
    {
        let pieces = run_pieces(&self, &|items| items.collect::<Vec<_>>());
        pieces.into_iter().flatten().collect()
    }

    /// Combines the items with `op`, each piece from `identity()`, then the
    /// pieces in order. `op` must be associative and `identity()` must be
    /// its identity, as in rayon.
    fn reduce<I, F>(self, identity: I, op: F) -> Self::Item
    where
        I: Fn() -> Self::Item + Sync,
        F: Fn(Self::Item, Self::Item) -> Self::Item + Sync,
    {
        let partials = run_pieces(&self, &|items| items.fold(identity(), &op));
        partials.into_iter().fold(identity(), &op)
    }

    /// Adds the items: each piece, then the pieces in order, so a
    /// floating-point sum has the same bits on any number of workers.
    fn sum<S>(self) -> S
    where
        S: Send + Sum<Self::Item> + Sum<S>,
    {
        let partials = run_pieces(&self, &|items| items.sum::<S>());
        partials.into_iter().sum()
    }

    /// Counts the items.
    fn count(self) -> usize {
        run_pieces(&self, &|items| items.count()).into_iter().sum()
    }

    /// The first item with the smallest key.
    fn min_by_key<K, F>(self, key: F) -> Option<Self::Item>
    where
        K: Ord,
        F: Fn(&Self::Item) -> K + Sync,
    {
        let partials = run_pieces(&self, &|items| items.min_by_key(&key));
        partials.into_iter().flatten().min_by_key(&key)
    }

    /// The last item with the largest key.
    fn max_by_key<K, F>(self, key: F) -> Option<Self::Item>
    where
        K: Ord,
        F: Fn(&Self::Item) -> K + Sync,
    {
        let partials = run_pieces(&self, &|items| items.max_by_key(&key));
        partials.into_iter().flatten().max_by_key(&key)
    }

    /// Whether `test` accepts any item. Every piece runs; none stops early.
    fn any<F>(self, test: F) -> bool
    where
        F: Fn(Self::Item) -> bool + Sync,
    {
        run_pieces(&self, &|mut items| Iterator::any(&mut items, &test))
            .into_iter()
            .any(|found| found)
    }

    /// Whether `test` accepts every item. Every piece runs; none stops early.
    fn all<F>(self, test: F) -> bool
    where
        F: Fn(Self::Item) -> bool + Sync,
    {
        run_pieces(&self, &|mut items| Iterator::all(&mut items, &test))
            .into_iter()
            .all(|held| held)
    }

    /// The first item, in order, that `test` accepts. Every piece runs.
    fn find_first<F>(self, test: F) -> Option<Self::Item>
    where
        F: Fn(&Self::Item) -> bool + Sync,
    {
        let partials = run_pieces(&self, &|mut items| Iterator::find(&mut items, &test));
        partials.into_iter().flatten().next()
    }
}

/// A loop whose position `i` gives exactly one item, so a piece's items can
/// be matched with another loop's or numbered.
pub trait IndexedParallelIterator: ParallelIterator {
    /// Pairs each item with its position.
    fn enumerate(self) -> Enumerate<Self> {
        Enumerate { input: self }
    }

    /// Pairs the items of two loops; the loop is as long as the shorter.
    fn zip<Z>(self, other: Z) -> Zip<Self, Z::Iter>
    where
        Z: IntoParallelIterator,
        Z::Iter: IndexedParallelIterator,
    {
        Zip { first: self, second: other.into_par_iter() }
    }
}

/// Something that becomes a parallel iterator: a `Vec` or a range, or a
/// slice by reference.
pub trait IntoParallelIterator {
    /// The parallel iterator.
    type Iter: ParallelIterator<Item = Self::Item>;
    /// What it gives.
    type Item: Send;

    /// Makes the parallel iterator.
    fn into_par_iter(self) -> Self::Iter;
}

impl<I: ParallelIterator> IntoParallelIterator for I {
    type Iter = I;
    type Item = I::Item;

    fn into_par_iter(self) -> I {
        self
    }
}
