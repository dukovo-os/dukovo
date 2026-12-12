// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The adapters: each wraps a loop and changes what a piece's iterator
//! gives, leaving the cutting into pieces to the source below it.

use std::ops::Range;

use super::iter::sealed::Sealed;
use super::iter::{IndexedParallelIterator, ParallelIterator};

/// The loop that `map` makes.
pub struct Map<I, F> {
    pub(super) input: I,
    pub(super) op: F,
}

impl<I, F, R> ParallelIterator for Map<I, F>
where
    I: ParallelIterator,
    R: Send,
    F: Fn(I::Item) -> R + Sync,
{
    type Item = R;

    fn input_len(&self) -> usize {
        self.input.input_len()
    }

    fn smallest_piece(&self) -> usize {
        self.input.smallest_piece()
    }

    fn piece(&self, range: Range<usize>) -> impl Iterator<Item = R> {
        self.input.piece(range).map(&self.op)
    }
}

impl<I, F, R> IndexedParallelIterator for Map<I, F>
where
    I: IndexedParallelIterator,
    R: Send,
    F: Fn(I::Item) -> R + Sync,
{
}

/// The loop that `filter` makes.
pub struct Filter<I, F> {
    pub(super) input: I,
    pub(super) keep: F,
}

impl<I, F> ParallelIterator for Filter<I, F>
where
    I: ParallelIterator,
    F: Fn(&I::Item) -> bool + Sync,
{
    type Item = I::Item;

    fn input_len(&self) -> usize {
        self.input.input_len()
    }

    fn smallest_piece(&self) -> usize {
        self.input.smallest_piece()
    }

    fn piece(&self, range: Range<usize>) -> impl Iterator<Item = I::Item> {
        self.input.piece(range).filter(&self.keep)
    }
}

/// The loop that `filter_map` makes.
pub struct FilterMap<I, F> {
    pub(super) input: I,
    pub(super) op: F,
}

impl<I, F, R> ParallelIterator for FilterMap<I, F>
where
    I: ParallelIterator,
    R: Send,
    F: Fn(I::Item) -> Option<R> + Sync,
{
    type Item = R;

    fn input_len(&self) -> usize {
        self.input.input_len()
    }

    fn smallest_piece(&self) -> usize {
        self.input.smallest_piece()
    }

    fn piece(&self, range: Range<usize>) -> impl Iterator<Item = R> {
        self.input.piece(range).filter_map(&self.op)
    }
}

/// The loop that `flat_map_iter` makes.
pub struct FlatMapIter<I, F> {
    pub(super) input: I,
    pub(super) op: F,
}

impl<I, F, U> ParallelIterator for FlatMapIter<I, F>
where
    I: ParallelIterator,
    U: IntoIterator,
    U::Item: Send,
    F: Fn(I::Item) -> U + Sync,
{
    type Item = U::Item;

    fn input_len(&self) -> usize {
        self.input.input_len()
    }

    fn smallest_piece(&self) -> usize {
        self.input.smallest_piece()
    }

    fn piece(&self, range: Range<usize>) -> impl Iterator<Item = U::Item> {
        self.input.piece(range).flat_map(&self.op)
    }
}

/// The loop that `with_min_len` makes.
pub struct WithMinLen<I> {
    pub(super) input: I,
    pub(super) smallest: usize,
}

impl<I: ParallelIterator> ParallelIterator for WithMinLen<I> {
    type Item = I::Item;

    fn input_len(&self) -> usize {
        self.input.input_len()
    }

    fn smallest_piece(&self) -> usize {
        self.smallest.max(self.input.smallest_piece())
    }

    fn piece(&self, range: Range<usize>) -> impl Iterator<Item = I::Item> {
        self.input.piece(range)
    }
}

impl<I: IndexedParallelIterator> IndexedParallelIterator for WithMinLen<I> {}

/// The loop that `enumerate` makes.
pub struct Enumerate<I> {
    pub(super) input: I,
}

impl<I: IndexedParallelIterator> ParallelIterator for Enumerate<I> {
    type Item = (usize, I::Item);

    fn input_len(&self) -> usize {
        self.input.input_len()
    }

    fn smallest_piece(&self) -> usize {
        self.input.smallest_piece()
    }

    fn piece(&self, range: Range<usize>) -> impl Iterator<Item = (usize, I::Item)> {
        range.clone().zip(self.input.piece(range))
    }
}

impl<I: IndexedParallelIterator> IndexedParallelIterator for Enumerate<I> {}

/// The loop that `zip` makes.
pub struct Zip<A, B> {
    pub(super) first: A,
    pub(super) second: B,
}

impl<A: IndexedParallelIterator, B: IndexedParallelIterator> ParallelIterator for Zip<A, B> {
    type Item = (A::Item, B::Item);

    fn input_len(&self) -> usize {
        self.first.input_len().min(self.second.input_len())
    }

    fn smallest_piece(&self) -> usize {
        self.first.smallest_piece().max(self.second.smallest_piece())
    }

    fn piece(&self, range: Range<usize>) -> impl Iterator<Item = Self::Item> {
        self.first.piece(range.clone()).zip(self.second.piece(range))
    }
}

impl<A: IndexedParallelIterator, B: IndexedParallelIterator> IndexedParallelIterator for Zip<A, B> {}

impl<I, F> Sealed for Map<I, F> {}
impl<I, F> Sealed for Filter<I, F> {}
impl<I, F> Sealed for FilterMap<I, F> {}
impl<I, F> Sealed for FlatMapIter<I, F> {}
impl<I> Sealed for WithMinLen<I> {}
impl<I> Sealed for Enumerate<I> {}
impl<A, B> Sealed for Zip<A, B> {}
