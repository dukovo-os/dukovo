// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `par_iter_mut`, `par_chunks_mut` and the stable sort, which change a
//! slice in place.
//!
//! The sort cannot move items between threads without `unsafe` or `Clone`,
//! so it sorts the items' keys instead: each piece sorts its run of
//! `(key, position)` pairs, runs are merged in pairs until one is left, and
//! the slice is permuted into that order by swaps. The position breaks ties,
//! which makes the result the stable one.

use std::cmp::Ordering;

use super::iter::{IndexedParallelIterator, IntoParallelIterator, ParallelIterator};
use super::source::{Owned, ParallelSlice};

/// Loops and sorts that change a slice in place.
pub trait ParallelSliceMut<T: Send> {
    /// The loop over the items by mutable reference; each is given to one
    /// piece.
    fn par_iter_mut(&mut self) -> Owned<&mut T>;

    /// The loop over mutable chunks of `chunk_len` items, the last one
    /// shorter if the length is not a multiple.
    ///
    /// # Panics
    ///
    /// If `chunk_len` is 0.
    fn par_chunks_mut(&mut self, chunk_len: usize) -> Owned<&mut [T]>;

    /// Sorts the slice by `key`, keeping equal keys in their order: the
    /// result of `slice::sort_by_key`.
    fn par_sort_by_key<K, F>(&mut self, key: F)
    where
        T: Sync,
        K: Ord + Send,
        F: Fn(&T) -> K + Sync;
}

impl<T: Send> ParallelSliceMut<T> for [T] {
    fn par_iter_mut(&mut self) -> Owned<&mut T> {
        self.into_par_iter()
    }

    fn par_chunks_mut(&mut self, chunk_len: usize) -> Owned<&mut [T]> {
        assert!(chunk_len != 0, "par_chunks_mut needs a chunk length above 0");
        Owned::new(self.chunks_mut(chunk_len))
    }

    fn par_sort_by_key<K, F>(&mut self, key: F)
    where
        T: Sync,
        K: Ord + Send,
        F: Fn(&T) -> K + Sync,
    {
        if self.len() < 2 {
            return;
        }
        let runs = sorted_runs(self, &key);
        let order = merge_all(runs);
        permute(self, order.into_iter().map(|(_, position)| position).collect());
    }
}

/// A key and the position of the item it belongs to.
type Keyed<K> = (K, usize);

/// Cuts `items` into runs by the length rule alone and sorts each run.
fn sorted_runs<T: Sync, K: Ord + Send>(
    items: &[T],
    key: &(dyn Fn(&T) -> K + Sync),
) -> Vec<Vec<Keyed<K>>> {
    let run_len = items.len().div_ceil(256);
    items
        .par_chunks(run_len)
        .enumerate()
        .map(|(run, chunk)| {
            let first = run * run_len;
            let mut keyed: Vec<Keyed<K>> =
                chunk.iter().enumerate().map(|(at, item)| (key(item), first + at)).collect();
            keyed.sort_by(by_key_then_position);
            keyed
        })
        .collect()
}

fn by_key_then_position<K: Ord>(left: &Keyed<K>, right: &Keyed<K>) -> Ordering {
    left.0.cmp(&right.0).then(left.1.cmp(&right.1))
}

/// Merges sorted runs, pairs of neighbors in parallel, until one is left.
fn merge_all<K: Ord + Send>(mut runs: Vec<Vec<Keyed<K>>>) -> Vec<Keyed<K>> {
    while runs.len() > 1 {
        let mut pairs = Vec::with_capacity(runs.len().div_ceil(2));
        let mut remaining = runs.into_iter();
        while let Some(first) = remaining.next() {
            pairs.push((first, remaining.next().unwrap_or_default()));
        }
        runs = pairs.into_par_iter().map(|(left, right)| merge(left, right)).collect();
    }
    runs.pop().unwrap_or_default()
}

fn merge<K: Ord>(left: Vec<Keyed<K>>, right: Vec<Keyed<K>>) -> Vec<Keyed<K>> {
    let mut merged = Vec::with_capacity(left.len() + right.len());
    let mut left = left.into_iter().peekable();
    let mut right = right.into_iter().peekable();
    while let (Some(next_left), Some(next_right)) = (left.peek(), right.peek()) {
        let from = if by_key_then_position(next_left, next_right).is_le() {
            &mut left
        } else {
            &mut right
        };
        merged.extend(from.next());
    }
    merged.extend(left);
    merged.extend(right);
    merged
}

/// Moves the item at `order[i]` to position `i`, for each `i`, by swaps
/// along each cycle of the permutation.
fn permute<T>(items: &mut [T], mut order: Vec<usize>) {
    for start in 0..items.len() {
        let mut here = start;
        loop {
            let from = std::mem::replace(&mut order[here], here);
            if from == start {
                break;
            }
            items.swap(here, from);
            here = from;
        }
    }
}
