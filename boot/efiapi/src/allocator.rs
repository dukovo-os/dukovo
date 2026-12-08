// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The global allocator, over the firmware's `AllocatePool`.
//!
//! A program declares it with `#[global_allocator] static ALLOCATOR:
//! efiapi::Allocator = efiapi::Allocator;`. Memory comes from the pool as
//! `EfiLoaderData`, which the kernel finds marked available in its memory
//! map. The pool aligns to 8 bytes; a layout that asks for more is served
//! by taking room for the alignment and for the pool's own pointer, which
//! is kept just before the aligned block. Once boot services have ended
//! there is no pool: `alloc` returns null and `dealloc` leaks, which is why
//! the stub allocates everything it needs before it ends them.

use core::alloc::{GlobalAlloc, Layout};
use core::ptr;

use r_efi::system::{BootServices, LOADER_DATA};

use crate::firmware::active_boot_services;

/// The alignment `AllocatePool` guarantees (UEFI 2.10, 7.2).
const POOL_ALIGNMENT: usize = 8;

/// The global allocator of a boot program.
pub struct Allocator;

// SAFETY: `alloc` returns null or a block of at least `layout.size()` bytes
// aligned to `layout.align()`, that no other block overlaps until `dealloc`
// frees it: a pool block is distinct, and an over-aligned block lies inside
// a pool block of its own.
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let Some(boot) = active_boot_services() else {
            return ptr::null_mut();
        };
        if layout.align() <= POOL_ALIGNMENT {
            return allocate_pool(boot, layout.size());
        }
        let Some(size) = layout.size().checked_add(layout.align() + POOL_ALIGNMENT) else {
            return ptr::null_mut();
        };
        let pool = allocate_pool(boot, size);
        if pool.is_null() {
            return ptr::null_mut();
        }
        // The first aligned address with room before it for the pool's pointer.
        let offset = (pool.addr() + POOL_ALIGNMENT).next_multiple_of(layout.align()) - pool.addr();
        let block = pool.wrapping_add(offset);
        // SAFETY: `block` is at least 8 bytes into the pool block and 8-byte
        // aligned (the layout's alignment is a larger power of two), and
        // `layout.size()` bytes still follow it within the block. Clippy sees
        // only a `u8` pointer cast to a wider type, so its alignment lint is
        // allowed for this cast.
        #[allow(clippy::cast_ptr_alignment)]
        unsafe {
            block.wrapping_sub(POOL_ALIGNMENT).cast::<*mut u8>().write(pool);
        }
        block
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let Some(boot) = active_boot_services() else {
            return;
        };
        let pool = if layout.align() <= POOL_ALIGNMENT {
            block
        } else {
            // SAFETY: `alloc` wrote the pool's pointer just before a block
            // of this alignment, which is 8-byte aligned (the lint is allowed
            // as above).
            #[allow(clippy::cast_ptr_alignment)]
            let stored = unsafe { block.wrapping_sub(POOL_ALIGNMENT).cast::<*mut u8>().read() };
            stored
        };
        // A block that cannot be freed stays allocated until the kernel
        // starts; `dealloc` has no way to say so.
        // SAFETY: `pool` is a block `alloc` took from the firmware's pool.
        let _ = unsafe { (boot.free_pool)(pool.cast()) };
    }
}

/// A block of `size` bytes from the firmware's pool, or null.
fn allocate_pool(boot: &BootServices, size: usize) -> *mut u8 {
    let mut block = ptr::null_mut();
    // SAFETY: AllocatePool writes the block's address into `block`.
    let status = unsafe { (boot.allocate_pool)(LOADER_DATA, size, &raw mut block) };
    if status.is_error() { ptr::null_mut() } else { block.cast() }
}
