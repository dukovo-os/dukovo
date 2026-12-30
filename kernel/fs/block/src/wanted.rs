// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Clean pages that are wanted back because memory is short.
//!
//! The thread that needs the memory waits while another one goes through
//! the caches, and may hold the lock of any of them meanwhile. So a cache
//! that somebody holds is passed over, which [`Wanted`] notes: its pages
//! may go at a later pass.
//!
//! Pages that programs have mapped cost more to take: every program's page
//! tables are changed for them, and one that uses them reads them again.
//! So the caches are gone through again for those ([`Reach`]), and only
//! if one said that it has some.

use radix_sync::{Mutex, MutexGuard};

/// Which clean pages a pass through the caches takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Those that no program has mapped.
    Unmapped,
    /// Those that no program used since the last look, too.
    Unused,
    /// All of them.
    Mapped,
}

/// One pass through the caches, or one for each [`Reach`]: how many pages
/// are wanted, how many went, and whether a cache was passed over.
#[derive(Debug)]
pub struct Wanted {
    left: usize,
    dropped: usize,
    passed_over: bool,
    reach: Reach,
    mapped_left: bool,
}

impl Wanted {
    /// A pass for up to `pages` pages.
    #[must_use]
    pub const fn new(pages: usize) -> Wanted {
        Wanted {
            left: pages,
            dropped: 0,
            passed_over: false,
            reach: Reach::Unmapped,
            mapped_left: false,
        }
    }

    /// Which pages this pass takes.
    #[must_use]
    pub const fn reach(&self) -> Reach {
        self.reach
    }

    /// Notes that a cache has clean pages that this pass leaves to the
    /// programs that have them mapped.
    pub const fn leave_mapped(&mut self) {
        self.mapped_left = true;
    }

    /// Reaches further for the next pass; `false` if there is none to
    /// make, as when enough pages went. Pages that programs use go only
    /// when no others did: a program that goes through more than memory
    /// holds then waits for its own pages, and nothing else fails for
    /// want of memory that could be had.
    pub const fn reach_further(&mut self) -> bool {
        if self.left == 0 || !self.mapped_left {
            return false;
        }
        self.reach = match self.reach {
            Reach::Unmapped => Reach::Unused,
            Reach::Unused if self.dropped == 0 => Reach::Mapped,
            Reach::Unused | Reach::Mapped => return false,
        };
        self.mapped_left = false;
        true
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
