// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Clean pages that are wanted back because memory is short.
//!
//! The thread that needs the memory waits while another one goes through
//! the caches, and may hold the lock of any of them meanwhile. So a cache
//! that somebody holds is passed over, which [`Wanted`] notes: its pages
//! may go at a later pass.

use radix_sync::{Mutex, MutexGuard};

/// One pass through the caches: how many pages are wanted, how many went,
/// and whether a cache was passed over.
#[derive(Debug)]
pub struct Wanted {
    left: usize,
    dropped: usize,
    passed_over: bool,
}

impl Wanted {
    /// A pass for up to `pages` pages.
    #[must_use]
    pub const fn new(pages: usize) -> Wanted {
        Wanted { left: pages, dropped: 0, passed_over: false }
    }

    /// How many more pages are wanted.
    #[must_use]
    pub const fn left(&self) -> usize {
        self.left
    }

    /// How many pages went.
    #[must_use]
    pub const fn dropped(&self) -> usize {
        self.dropped
    }

    /// Whether somebody held a cache that may have pages to drop.
    #[must_use]
    pub const fn passed_over(&self) -> bool {
        self.passed_over
    }

    /// Counts `pages` that went.
    pub const fn count(&mut self, pages: usize) {
        self.left = self.left.saturating_sub(pages);
        self.dropped = self.dropped.saturating_add(pages);
    }

    /// What `cache` guards, if pages are still wanted and nobody holds it.
    pub fn hold<'c, T>(&mut self, cache: &'c Mutex<T>) -> Option<MutexGuard<'c, T>> {
        if self.left == 0 {
            return None;
        }
        let held = cache.try_lock();
        self.passed_over |= held.is_none();
        held
    }
}
