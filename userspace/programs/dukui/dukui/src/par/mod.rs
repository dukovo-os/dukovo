// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Parallel loops on the app's CPU pool (sections 18.5 and 38.5 of the
//! design), with the names apps know from rayon.
//!
//! ```
//! use dukui::par::prelude::*;
//!
//! let squares: Vec<u64> = (0..1000u64).into_par_iter().map(|n| n * n).collect();
//! assert_eq!(squares[12], 144);
//!
//! let words = ["a", "bb", "ccc"];
//! let letters: usize = words.par_iter().map(|word| word.len()).sum();
//! assert_eq!(letters, 6);
//! ```
//!
//! # How a loop runs
//!
//! A loop is a chain of adapters (`map`, `filter`, ...) over a source (a
//! slice, a `Vec`, a range) ended by a consumer (`collect`, `sum`, ...).
//! Nothing runs before the consumer. The consumer asks `iter::run_pieces`
//! to cut the source's positions into pieces, and `pool::run_loop` runs each
//! piece on the calling thread and on the CPU pool's helpers. A piece is
//! the chain over a range of positions as a plain sequential iterator, and
//! the consumer's own work on it (a sum, a count, a collect into a `Vec`).
//! The consumer then combines the pieces' results in piece order.
//!
//! Pieces are cut by the source's length alone, never by the number of
//! workers: at most 256 of them, each holding at least `with_min_len` items.
//! So `collect`, `reduce` and even a floating-point `sum` give the same bits
//! on one worker or sixty-four. A loop runs at the priority of the work that
//! starts it, and a loop on a blocking thread waits while the pool runs it.
//!
//! The prelude holds the traits that give slices, `Vec`s and ranges their
//! `par_iter` and friends, and the iterators their adapters and consumers.
//! DukUI's `Keys` is a tree of chunks, not a slice, so it gets its loops
//! through a copy of its keys (`keys.to_vec().par_iter()`):
//!
//! ```
//! use dukui::Keys;
//! use dukui::par::prelude::*;
//!
//! let keys: Keys<u32> = [1, 2, 3].into();
//! let total: u32 = keys.to_vec().par_iter().sum();
//! assert_eq!(total, 6);
//! ```
//!
//! # Where to look
//!
//! - A loop gives a wrong result: the chain's piece in `par/adapters.rs`
//!   or `par/source.rs`, and the
//!   consumer's combining step in `par/iter.rs`. `with_workers(1, ..)` runs
//!   the same pieces on one thread.
//! - A loop is slow: `pool::run_loop` logs one that runs on the UI thread
//!   for over 2 ms; a loop with few, heavy items wants `with_min_len(1)`
//!   (the default) and one with many cheap items a larger `with_min_len`.
//! - A panic in a closure reaches the thread that started the loop, from
//!   `pool::run_loop`.

mod adapters;
mod iter;
mod scope;
mod sort;
mod source;
#[cfg(test)]
mod tests;

use std::any::Any;
use std::future::Future;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};

use tokio::sync::oneshot;

use crate::pool;

pub use adapters::{Enumerate, Filter, FilterMap, FlatMapIter, Map, WithMinLen, Zip};
pub use iter::{IndexedParallelIterator, IntoParallelIterator, ParallelIterator};
pub use scope::{Scope, scope};
pub use sort::ParallelSliceMut;
pub use source::{Chunks, Owned, ParallelSlice, RangeIter, SliceIter};

/// The traits that give collections `par_iter` and the other loop calls:
/// `use dukui::par::prelude::*;`.
pub mod prelude {
    pub use super::{
        IndexedParallelIterator, IntoParallelIterator, ParallelIterator, ParallelSlice,
        ParallelSliceMut,
    };
}

/// Gives how many CPU workers there are now: the CPUs the app may use.
#[must_use]
pub fn workers() -> usize {
    pool::workers()
}

/// Runs `left` and `right`, on two threads when the CPU pool has a free one,
/// and returns both results.
///
/// # Panics
///
/// Again with a panic of either closure, once neither runs.
pub fn join<A, B, RA, RB>(left: A, right: B) -> (RA, RB)
where
    A: FnOnce() -> RA + Send,
    B: FnOnce() -> RB + Send,
    RA: Send,
    RB: Send,
{
    enum Side<L, R> {
        Left(L),
        Right(R),
    }
    let left = Mutex::new(Some(left));
    let right = Mutex::new(Some(right));
    let sides = pool::run_loop(pool::priority(), 2, workers().saturating_sub(1), &|piece| {
        if piece == 0 { Side::Left(take_once(&left)()) } else { Side::Right(take_once(&right)()) }
    });
    let mut sides = sides.into_iter();
    match (sides.next(), sides.next()) {
        (Some(Side::Left(left)), Some(Side::Right(right))) => (left, right),
        _ => unreachable!("a loop of two pieces gives the left result, then the right"),
    }
}

/// Takes the work out of a slot that its one piece owns.
fn take_once<W>(slot: &Mutex<Option<W>>) -> W {
    slot.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .unwrap_or_else(|| unreachable!("a piece runs once"))
}

/// Runs `work` on the CPU pool at the current priority and gives its result,
/// so an async task never blocks the runtime's threads while it computes.
///
/// The work is queued when `compute` is called, not when the future is first
/// polled.
///
/// # Panics
///
/// The future panics with `work`'s panic when it is awaited, and when the
/// CPU pool ends before it runs the work.
pub fn compute<T, W>(work: W) -> impl Future<Output = T> + Send
where
    T: Send + 'static,
    W: FnOnce() -> T + Send + 'static,
{
    let (sender, receiver) = oneshot::channel::<Result<T, Box<dyn Any + Send>>>();
    pool::pools().cpu.push(
        pool::priority(),
        (),
        false,
        Box::new(move || {
            // A dropped receiver means the future was dropped: nobody wants the result.
            drop(sender.send(panic::catch_unwind(AssertUnwindSafe(work))));
        }),
    );
    async move {
        match receiver.await {
            Ok(Ok(result)) => result,
            Ok(Err(panic)) => panic::resume_unwind(panic),
            Err(_) => panic!("the CPU pool ended before it ran a compute job"),
        }
    }
}
