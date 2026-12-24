// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An allocator that counts what a program allocates, for measuring builds.
//! It hands every call on to the system's allocator. A program that wants
//! the counts names it:
//!
//! ```
//! #[global_allocator]
//! static ALLOCATOR: sysapi::alloc_count::Counting = sysapi::alloc_count::Counting;
//! ```

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering};

static CALLS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);

/// The system's allocator, counting the calls that allocate and the bytes
/// they ask for.
#[derive(Debug)]
pub struct Counting;

/// The allocations made through [`Counting`] since the program started and
/// the bytes they asked for, both 0 where the program did not name it.
#[must_use]
pub fn counts() -> (u64, u64) {
    (CALLS.load(Ordering::Relaxed), BYTES.load(Ordering::Relaxed))
}

fn count(bytes: usize) {
    CALLS.fetch_add(1, Ordering::Relaxed);
    BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
}

// SAFETY: every method passes its arguments unchanged to `System`, which
// upholds `GlobalAlloc`'s contract, and counting allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: the caller upholds `alloc`'s contract for `layout`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: the caller upholds `alloc_zeroed`'s contract for `layout`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        // SAFETY: the caller got `block` from this allocator, so from
        // `System`, with `layout`, and upholds `realloc`'s contract.
        unsafe { System.realloc(block, layout, size) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: the caller got `block` from this allocator, so from
        // `System`, with `layout`.
        unsafe { System.dealloc(block, layout) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_allocation_and_its_growth_are_counted_and_its_end_is_not() {
        let layout = Layout::from_size_align(64, 8).unwrap();
        let before = counts();
        // SAFETY: `layout` has a size over 0, `realloc` and `dealloc` take
        // the block with the layout it has then, and nothing else uses it.
        unsafe {
            let block = Counting.alloc_zeroed(layout);
            assert!(!block.is_null());
            assert_eq!(*block.add(63), 0);
            let block = Counting.realloc(block, layout, 128);
            assert!(!block.is_null());
            Counting.dealloc(block, Layout::from_size_align(128, 8).unwrap());
        }
        let after = counts();
        // Nothing else in this process names the allocator.
        assert_eq!((after.0 - before.0, after.1 - before.1), (2, 192));
    }
}
