// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The number by which a virtual machine's host tells it that it was
//! taken up from a snapshot (the VM Generation ID, ADR 1253), read for the
//! random number generator: 16 bytes of memory that the host writes before
//! the machine's CPUs run again.

use core::sync::atomic::{AtomicUsize, Ordering};

use radix_random::Watch;

use crate::paging::{self, Access, Cache};
use crate::{memory, random};

/// How many bytes the host writes.
const LEN: u64 = 16;

/// Where the number is mapped; 0 until [`watch`] has mapped it.
static NUMBER: AtomicUsize = AtomicUsize::new(0);

/// Watches the 16 bytes at `phys`. The address is the firmware's word
/// alone, so it is taken only if all 16 bytes lie in memory the firmware
/// has reserved, which the kernel hands to nobody.
pub fn watch(phys: u64) -> Result<(), &'static str> {
    if NUMBER.load(Ordering::Relaxed) != 0 {
        return Err("one is watched already");
    }
    let end = phys.checked_add(LEN).ok_or("its address runs past the end of memory")?;
    if !phys.is_multiple_of(align_of::<u64>() as u64) {
        return Err("its address is no multiple of 8");
    }
    if !radix_hal::boot::firmware_keeps(memory::memory_map(), phys..end) {
        return Err("its address is not in memory the firmware reserved");
    }
    // ACPI's memory is in the direct map. What the firmware lists as
    // reserved is not, and is mapped as what it is: ordinary memory.
    let number = if memory::is_ram(phys..end) {
        memory::phys_to_virt(phys)
    } else {
        paging::try_map_physical(phys, LEN, Access::ReadOnly, Cache::WriteBack)
            .ok_or("it cannot be mapped")?
    };
    NUMBER.store(number, Ordering::Release);
    if radix_random::watch(Watch { read, gather: random::gather }) {
        Ok(())
    } else {
        Err("one is watched already")
    }
}

/// Reads the number.
fn read() -> [u64; 2] {
    let number = NUMBER.load(Ordering::Relaxed) as *const u64;
    // SAFETY: only `watch` hands this function out, after it stored the
    // address of 16 mapped bytes, aligned for a `u64`, in memory the
    // firmware keeps: the mapping stays for good and nothing in the kernel
    // writes there. The host does, and only while no CPU of the machine
    // runs; the reads are volatile, so that each is made anew.
    unsafe { [number.read_volatile(), number.add(1).read_volatile()] }
}
