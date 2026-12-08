// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The processor: the time-stamp counter, one CPUID feature and the
//! paging mode the firmware runs in.
//!
//! The boot manager reads the counter at its start and when the kernel is
//! about to be started, for the times `startup(8)` shows (design 3.6.9); the
//! hand-off asks whether the processor maps 1 GiB pages, to build the
//! identity map from fewer tables, and whether the firmware pages with five
//! levels, to build the map's top as the processor will read it.

use core::arch::asm;
use core::arch::x86_64::{__cpuid, _rdtsc};

/// CR4's bit for five-level paging (`LA57`).
pub(crate) const CR4_LA57: u64 = 1 << 12;

/// The highest extended CPUID leaf is read from leaf 0x8000_0000.
const EXTENDED_LEAVES: u32 = 0x8000_0000;

/// The leaf whose EDX bit 26 says 1 GiB pages exist.
const EXTENDED_FEATURES: u32 = 0x8000_0001;

/// The processor's time-stamp counter, which counts cycles at a rate that
/// does not change with the clock speed on the processors Dukovo runs on.
pub fn rdtsc() -> u64 {
    // SAFETY: RDTSC reads a counter every x86-64 processor has.
    unsafe { _rdtsc() }
}

/// Whether the processor maps 1 GiB pages (CPUID 0x8000_0001, EDX bit 26).
pub fn has_1gib_pages() -> bool {
    // CPUID is available on every x86-64 processor.
    let highest = __cpuid(EXTENDED_LEAVES).eax;
    if highest < EXTENDED_FEATURES {
        return false;
    }
    __cpuid(EXTENDED_FEATURES).edx & (1 << 26) != 0
}

/// Whether the firmware runs with five levels of page tables (CR4.LA57),
/// as some server firmware does. The bit cannot change while the processor
/// is in long mode, so the hand-off's map then needs a fifth level on top.
pub fn five_level_paging() -> bool {
    let cr4: u64;
    // SAFETY: reading CR4 changes nothing, and boot programs run at the
    // processor's highest privilege, where the read is allowed.
    unsafe { asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags)) };
    cr4 & CR4_LA57 != 0
}
