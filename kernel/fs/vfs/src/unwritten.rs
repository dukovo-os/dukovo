// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The memory that changes no disk has yet take, over every filesystem.
//!
//! None of it can be dropped before it is written, so the kernel holds
//! those who make changes to a share of memory ([`pages`]). The pages of
//! files are one part, which their page caches count
//! ([`crate::cache::dirty_pages`]). The other is what a filesystem keeps
//! beside them, such as the blocks of its trees that a running transaction
//! made: a program that makes many empty files writes no page of a file,
//! and fills memory with these alone. A filesystem counts them in a
//! [`Held`] beside each list of them.

use core::sync::atomic::{AtomicUsize, Ordering};

use radix_block::PAGE_SIZE;

use crate::cache;

/// The bytes counted by every [`Held`].
static HELD: AtomicUsize = AtomicUsize::new(0);

/// The pages of memory that wait for a disk: the dirty pages of files, and
/// what filesystems hold beside them.
pub fn pages() -> usize {
    cache::dirty_pages() + held_pages()
}

/// The pages of memory that filesystems hold for changes beside the pages
/// of files.
pub fn held_pages() -> usize {
    HELD.load(Ordering::Relaxed) / PAGE_SIZE
}

/// The bytes that one list of a filesystem's changes takes, part of
/// [`pages`] while it lives. It is kept under the lock of its list, and
/// goes with it.
#[derive(Debug, Default)]
pub struct Held {
    bytes: usize,
}

impl Held {
    /// The count of an empty list.
    pub const fn new() -> Held {
        Held { bytes: 0 }
    }

    /// Counts `bytes` more.
    pub fn add(&mut self, bytes: usize) {
        self.bytes += bytes;
        HELD.fetch_add(bytes, Ordering::Relaxed);
    }

    /// Counts `bytes` less, or none once there are fewer: a count that
    /// wrapped would hold every writer for good.
    pub fn less(&mut self, bytes: usize) {
        let bytes = bytes.min(self.bytes);
        self.bytes -= bytes;
        HELD.fetch_sub(bytes, Ordering::Relaxed);
    }

    /// Takes the count out, for a list that is taken out whole to be
    /// written: it stays part of [`pages`] until the one returned goes.
    pub fn take(&mut self) -> Held {
        core::mem::take(self)
    }

    /// The bytes counted.
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.less(self.bytes);
    }
}
