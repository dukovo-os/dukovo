// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The memory of the crate's own lists: the kernel's heap, or for the
//! tests and Kani the host's. Every buffer of the stack is lent to it
//! (ADR 0180) and is none of these.

// The kernel's heap is the kernel's alone.
#[cfg(any(test, kani))]
use radix_mm as _;

/// The allocator of the crate's lists.
#[cfg(not(any(test, kani)))]
pub type Alloc = radix_mm::Kmalloc;
/// The allocator of the crate's lists.
#[cfg(any(test, kani))]
pub type Alloc = alloc::alloc::Global;

/// The allocator, to pass to `new_in`: it may wait for memory, as the
/// lists grow in threads that may.
#[cfg(not(any(test, kani)))]
pub const ALLOC: Alloc = radix_mm::HEAP.with(radix_mm::Flags::MAY_SLEEP);
/// The allocator, to pass to `new_in`.
#[cfg(any(test, kani))]
pub const ALLOC: Alloc = alloc::alloc::Global;
