// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An allocator that ends the program once it holds more memory than it may,
//! for one that reads what a stranger wrote (ADR 1229): a file of a few
//! kilobytes can ask for all the memory there is. Radix keeps RLIMIT_AS for
//! programs to read and holds nobody to it (radix-posix(7)). A program that
//! is to have at most 64 MiB says so:
//!
//! ```
//! use sysapi::alloc_limit::Limited;
//!
//! #[global_allocator]
//! static ALLOCATOR: Limited = Limited::new(64 << 20);
//! ```
//!
//! Counted is what the program asked for and has not given back. Its code,
//! its stacks and the files it maps come on top.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::walls;

/// The system's allocator, for a program of one thread that holds at most so
/// many bytes at a time. It ends the program without a word at the first one
/// over them.
#[derive(Debug)]
pub struct Limited {
    most: usize,
    held: AtomicUsize,
}

impl Limited {
    /// For at most `most` bytes.
    #[must_use]
    pub const fn new(most: usize) -> Limited {
        Limited { most, held: AtomicUsize::new(0) }
    }

    fn takes(&self, bytes: usize) {
        // Relaxed: the count stands for nothing but itself.
        let before = self.held.fetch_add(bytes, Ordering::Relaxed);
        if before.saturating_add(bytes) > self.most {
            walls::end();
        }
    }

    fn gives_back(&self, bytes: usize) {
        self.held.fetch_sub(bytes, Ordering::Relaxed);
    }

    /// `block`, for which `bytes` were taken, that go back if there is none.
    fn had(&self, block: *mut u8, bytes: usize) -> *mut u8 {
        if block.is_null() {
            self.gives_back(bytes);
        }
        block
    }
}

// SAFETY: every method passes its arguments unchanged to `System`, which
// upholds `GlobalAlloc`'s contract, and counting allocates nothing.
unsafe impl GlobalAlloc for Limited {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.takes(layout.size());
        // SAFETY: the caller upholds `alloc`'s contract for `layout`.
        self.had(unsafe { System.alloc(layout) }, layout.size())
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        self.takes(layout.size());
        // SAFETY: the caller upholds `alloc_zeroed`'s contract for `layout`.
        self.had(unsafe { System.alloc_zeroed(layout) }, layout.size())
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let more = size.saturating_sub(layout.size());
        self.takes(more);
        // SAFETY: the caller got `block` from this allocator, so from
        // `System`, with `layout`, and upholds `realloc`'s contract.
        let block = self.had(unsafe { System.realloc(block, layout, size) }, more);
        if !block.is_null() {
            self.gives_back(layout.size().saturating_sub(size));
        }
        block
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: the caller got `block` from this allocator, so from
        // `System`, with `layout`.
        unsafe { System.dealloc(block, layout) };
        self.gives_back(layout.size());
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    fn held(allocator: &Limited) -> usize {
        allocator.held.load(Ordering::Relaxed)
    }

    fn of(size: usize) -> Layout {
        Layout::from_size_align(size, 8).unwrap()
    }

    #[test]
    fn what_is_held_counts_and_what_was_given_back_does_not() {
        let allocator = Limited::new(1_000);
        for _ in 0..3 {
            // SAFETY: the layouts have a size over 0, `realloc` and `dealloc`
            // take the block with the layout it has then, and nothing else
            // uses it.
            unsafe {
                let block = allocator.alloc_zeroed(of(400));
                assert!(!block.is_null());
                let block = allocator.realloc(block, of(400), 1_000);
                assert_eq!(held(&allocator), 1_000);
                let block = allocator.realloc(block, of(1_000), 100);
                assert_eq!(held(&allocator), 100);
                let other = allocator.alloc(of(900));
                assert_eq!(held(&allocator), 1_000);
                allocator.dealloc(other, of(900));
                allocator.dealloc(block, of(100));
            }
            assert_eq!(held(&allocator), 0);
        }
    }

    /// Set for the process that [`a_byte_too_many_ends_the_program`] starts.
    const APART: &str = "SYSAPI_TEST_ALLOC_LIMIT";

    #[test]
    fn a_byte_too_many_ends_the_program() {
        if std::env::var_os(APART).is_some() {
            let allocator = Limited::new(1_000);
            // SAFETY: the layouts have a size over 0.
            let least = unsafe { allocator.alloc(of(1_000)) };
            println!("had it: {}", !least.is_null());
            // SAFETY: as above.
            let more = unsafe { allocator.alloc(of(1)) };
            println!("went on: {}", !more.is_null());
            return;
        }
        let name = "alloc_limit::tests::a_byte_too_many_ends_the_program";
        let ran = Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--nocapture"])
            .env(APART, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(ran.status.success() && said.contains("had it: true"), "{said}");
        assert!(!said.contains("went on"), "{said}");
    }
}
