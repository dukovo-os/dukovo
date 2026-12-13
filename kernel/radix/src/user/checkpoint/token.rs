// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Identity tokens (ADR 0957): the numbers a checkpoint's records name a
//! shared object by, so that equal tokens are the same object, and a
//! restore makes it once. Region records name shared pages by them, and
//! file records name open files, pipes, datagram queues, terminals and
//! memory files' pages; one key serves all, so a memory file's pages and
//! a mapping of them answer the same token.
//!
//! A token is SipHash-2-4 of what the object is and its serial number,
//! with a key the kernel makes at its first use: it tells two names of
//! one object apart from others, and says nothing of the kernel, such as
//! where the object is in its memory, to anyone without the key.

use core::hash::Hasher;
use core::sync::atomic::{AtomicU64, Ordering};

use crate::user::memory::SharedPages;

/// What a token names: each kind numbers its objects on its own, so it
/// is hashed in with the number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    /// Shared pages, by their serial number.
    Pages = 1,
    /// An open file (a description), by where it is: a checkpoint is of a
    /// frozen domain, none of whose open files goes while it is
    /// described, and no two open files are at one place at once.
    Description = 2,
    /// A pipe, or one way of a stream socket's connection, by its number.
    Pipe = 3,
    /// A datagram socket's queue, by where it is, as a description.
    Inbox = 4,
    /// A pseudo-terminal, by its number.
    Terminal = 5,
}

/// The key, made at its first use.
static KEY: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// The token of the object of kind `named` numbered `serial`.
pub fn token(named: Named, serial: u64) -> u64 {
    let key = |at: usize| {
        let made = crate::user::random::u64() | 1;
        match KEY[at].compare_exchange(0, made, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => made,
            Err(kept) => kept,
        }
    };
    let [k0, k1] = [0, 1].map(|at| match KEY[at].load(Ordering::Relaxed) {
        0 => key(at),
        kept => kept,
    });
    // SipHash-2-4, which core keeps only as a deprecated name: a keyed
    // hash that no one without the key can turn back.
    #[allow(deprecated, reason = "core's SipHasher is SipHash-2-4, still the one wanted")]
    let mut hasher = core::hash::SipHasher::new_with_keys(k0, k1);
    hasher.write_u64(named as u64);
    hasher.write_u64(serial);
    hasher.finish()
}

/// The token of shared pages.
pub fn pages(pages: &SharedPages) -> u64 {
    token(Named::Pages, pages.serial())
}

/// The token of what is at `address`, of kind `named`.
pub fn of_address(named: Named, address: usize) -> u64 {
    token(named, address as u64)
}
