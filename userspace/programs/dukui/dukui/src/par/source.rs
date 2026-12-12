// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sources: slices, `Vec`s and ranges, where a loop starts.
//!
//! A source that only reads (a slice, a range) gives its items for any range
//! of positions. A source that gives away what it owns (`Vec::into_par_iter`,
//! `par_iter_mut`, `par_chunks_mut`) cannot hand one `&mut` or owned item to
//! two pieces, and `unsafe` is not allowed, so it splits up front: every item
//! waits in a slot of its own, and the piece that has the item's position
//! takes it out.

use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use super::iter::sealed::Sealed;
use super::iter::{IndexedParallelIterator, IntoParallelIterator, ParallelIterator};

/// Items a loop gives away, each in a slot that its piece empties.
pub struct Owned<T> {
    slots: Vec<Mutex<Option<T>>>,
}

impl<T: Send> Owned<T> {
    pub(super) fn new(items: impl Iterator<Item = T>) -> Owned<T> {
        Owned { slots: items.map(|item| Mutex::new(Some(item))).collect() }
    }
}

impl<T: Send> ParallelIterator for Owned<T> {
    type Item = T;

    fn input_len(&self) -> usize {
        self.slots.len()
    }

    fn piece(&self, range: Range<usize>) -> impl Iterator<Item = T> {
        self.slots[range].iter().map(|slot| {
            slot.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
                .unwrap_or_else(|| unreachable!("a piece is asked for once"))
        })
    }
}

impl<T: Send> IndexedParallelIterator for Owned<T> {}

impl<T: Send> IntoParallelIterator for Vec<T> {
    type Iter = Owned<T>;
    type Item = T;

    fn into_par_iter(self) -> Owned<T> {
        Owned::new(self.into_iter())
    }
}

impl<'data, T: Send> IntoParallelIterator for &'data mut [T] {
    type Iter = Owned<&'data mut T>;
    type Item = &'data mut T;

    fn into_par_iter(self) -> Owned<&'data mut T> {
        Owned::new(self.iter_mut())
    }
}

/// The loop over a slice's items by reference.
pub struct SliceIter<'data, T> {
    items: &'data [T],
}

impl<'data, T: Sync> ParallelIterator for SliceIter<'data, T> {
    type Item = &'data T;

    fn input_len(&self) -> usize {
        self.items.len()
    }

    fn piece(&self, range: Range<usize>) -> impl Iterator<Item = &'data T> {
        self.items[range].iter()
    }
}

impl<T: Sync> IndexedParallelIterator for SliceIter<'_, T> {}

impl<'data, T: Sync> IntoParallelIterator for &'data [T] {
    type Iter = SliceIter<'data, T>;
    type Item = &'data T;

    fn into_par_iter(self) -> SliceIter<'data, T> {
        SliceIter { items: self }
    }
}

/// The loop over a slice's chunks, each a slice of up to `chunk_len` items.
pub struct Chunks<'data, T> {
    items: &'data [T],
    chunk_len: usize,
}

impl<'data, T: Sync> ParallelIterator for Chunks<'data, T> {
    type Item = &'data [T];

    fn input_len(&self) -> usize {
        self.items.len().div_ceil(self.chunk_len)
    }

    fn piece(&self, range: Range<usize>) -> impl Iterator<Item = &'data [T]> {
        let start = range.start * self.chunk_len;
        let end = (range.end * self.chunk_len).min(self.items.len());
        self.items[start..end].chunks(self.chunk_len)
    }
}

impl<T: Sync> IndexedParallelIterator for Chunks<'_, T> {}

/// Loops over a slice, which a `Vec` and an array reach by dereferencing.
pub trait ParallelSlice<T: Sync> {
    /// The loop over the items by reference.
    fn par_iter(&self) -> SliceIter<'_, T>;

    /// The loop over chunks of `chunk_len` items, the last one shorter if
    /// the length is not a multiple.
    ///
    /// # Panics
    ///
    /// If `chunk_len` is 0.
    fn par_chunks(&self, chunk_len: usize) -> Chunks<'_, T>;
}

impl<T: Sync> ParallelSlice<T> for [T] {
    fn par_iter(&self) -> SliceIter<'_, T> {
        SliceIter { items: self }
    }

    fn par_chunks(&self, chunk_len: usize) -> Chunks<'_, T> {
        assert!(chunk_len != 0, "par_chunks needs a chunk length above 0");
        Chunks { items: self, chunk_len }
    }
}

/// The loop over a range of integers.
pub struct RangeIter<N> {
    start: N,
    end: N,
}

/// Ranges of integers become loops. The length is the distance between the
/// ends (`abs_diff`, so the widest `i32` and `i64` ranges do not overflow),
/// and a position is below it, so adding the position to the start with
/// wrapping arithmetic gives the item: the sum is right modulo the type's
/// width, and the item lies inside the range.
macro_rules! range_loops {
    ($($int:ty),*) => {$(
        impl ParallelIterator for RangeIter<$int> {
            type Item = $int;

            fn input_len(&self) -> usize {
                if self.end <= self.start {
                    return 0;
                }
                usize::try_from(self.end.abs_diff(self.start)).unwrap_or(usize::MAX)
            }

            fn piece(&self, range: Range<usize>) -> impl Iterator<Item = $int> {
                self.start.wrapping_add(range.start as $int)
                    ..self.start.wrapping_add(range.end as $int)
            }
        }

        impl IndexedParallelIterator for RangeIter<$int> {}

        impl IntoParallelIterator for Range<$int> {
            type Iter = RangeIter<$int>;
            type Item = $int;

            fn into_par_iter(self) -> RangeIter<$int> {
                RangeIter { start: self.start, end: self.end }
            }
        }
    )*};
}

range_loops!(usize, u32, u64, i32, i64);

impl<T> Sealed for Owned<T> {}
impl<T> Sealed for SliceIter<'_, T> {}
impl<T> Sealed for Chunks<'_, T> {}
impl<N> Sealed for RangeIter<N> {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_widest_ranges_keep_every_item() {
        let widest = (i32::MIN..i32::MAX).into_par_iter();
        assert_eq!(widest.input_len(), u32::MAX as usize);
        let len = widest.input_len();
        assert_eq!(widest.piece(0..2).collect::<Vec<_>>(), [i32::MIN, i32::MIN + 1]);
        assert_eq!(widest.piece(len - 2..len).collect::<Vec<_>>(), [i32::MAX - 2, i32::MAX - 1]);

        let wide = (0..u32::MAX).into_par_iter();
        assert_eq!(wide.input_len(), u32::MAX as usize);
        assert_eq!(wide.piece(len - 1..len).collect::<Vec<_>>(), [u32::MAX - 1]);

        let wide = (i64::MIN..i64::MAX).into_par_iter();
        assert_eq!(wide.input_len(), u64::MAX as usize);
        assert_eq!(wide.piece(0..1).collect::<Vec<_>>(), [i64::MIN]);
    }

    #[test]
    fn an_empty_or_backward_range_has_no_items() {
        assert_eq!((5usize..5).into_par_iter().input_len(), 0);
        let (high, low) = (5i32, -5i32);
        assert_eq!((high..low).into_par_iter().input_len(), 0);
        assert_eq!((-3i64..4).into_par_iter().input_len(), 7);
    }
}
