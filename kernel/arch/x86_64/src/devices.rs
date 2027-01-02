// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Device support for drivers (`radix_hal::Devices`): mapping registers,
//! DMA memory (mapped for its device behind an IOMMU, [`iommu`]), the
//! page cache's pages and message-signalled interrupts.
//!
//! Vectors [`FIRST`] to [`LAST`] are for devices. [`allocate`] hands one
//! out with the function it calls; a device raises it by writing the
//! [`MsiMessage`] it returns: the local APIC's address with the APIC ID of
//! the CPU it is for as destination (the boot CPU's for most devices),
//! and the vector, edge-triggered with fixed delivery (Intel SDM volume 3,
//! "Message Signalled Interrupts"). The message has eight bits for the
//! destination, so a CPU whose APIC ID is above 255 gets the boot CPU's
//! interrupts instead. Behind an IOMMU that remaps interrupts, the vector
//! gets an interrupt entry that only its device matches, and the message
//! is the one that picks it (ADR 0166); on VT-d with 32-bit APIC IDs the
//! entry can name any CPU. The dispatcher calls the function, then ends
//! the interrupt. A handler is
//! read with acquire ordering after its argument was stored, so a vector
//! whose message a device already knows never runs a half-registered
//! handler; freeing waits for nothing, so a driver frees its vector only
//! after its device has stopped sending.

use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use radix_hw::pci::{self, Address};
use radix_hw::{Dma, Mmio, MsiMessage, Page};
use radix_mm::{FRAMES, Flags, Owner};
use radix_sync::SpinLock;

use crate::memory::{self, PAGE};
use crate::{acpi, apic, iommu, paging, smp};

/// The first vector for devices.
pub const FIRST: u8 = 0x50;
/// The last vector for devices.
pub const LAST: u8 = 0xef;
const COUNT: usize = (LAST - FIRST) as usize + 1;

static HANDLERS: [AtomicUsize; COUNT] = [const { AtomicUsize::new(0) }; COUNT];
static ARGS: [AtomicUsize; COUNT] = [const { AtomicUsize::new(0) }; COUNT];
static COUNTS: [AtomicU64; COUNT] = [const { AtomicU64::new(0) }; COUNT];
/// Which device vectors are taken.
static TAKEN: SpinLock<[bool; COUNT]> = SpinLock::new([false; COUNT]);

/// Takes a free vector for `handler(arg)`, sent to CPU `cpu`, for the PCI
/// function `source` to raise (behind an IOMMU that remaps interrupts,
/// only it can), or for an I/O APIC input or the IOMMU's own interrupt
/// with `None`. `None` when no vector is free, or its IOMMU could not give
/// it an interrupt entry.
pub fn allocate(
    source: Option<Address>,
    cpu: usize,
    handler: fn(usize),
    arg: usize,
) -> Option<(u32, MsiMessage)> {
    let index = {
        let mut taken = TAKEN.lock_irq();
        let index = taken.iter().position(|taken| !taken)?;
        taken[index] = true;
        index
    };
    ARGS[index].store(arg, Ordering::Relaxed);
    HANDLERS[index].store(handler as usize, Ordering::Release);
    let vector = u32::from(FIRST) + index as u32;
    let boot = smp::info(0).map_or(0, |found| found.hardware_id);
    let wanted =
        smp::info(cpu).filter(|found| found.online).map_or(boot, |found| found.hardware_id);
    let remapped = match source {
        Some(source) => iommu::remap(source, vector as u8, wanted, boot),
        None => iommu::Remap::Off,
    };
    let message = match remapped {
        iommu::Remap::To(message) => message,
        iommu::Remap::Off => {
            let destination = u64::from(if wanted <= 0xff { wanted } else { boot & 0xff });
            MsiMessage { address: 0xfee0_0000 | (destination << 12), data: vector }
        }
        iommu::Remap::Failed => {
            free(vector);
            return None;
        }
    };
    Some((vector, message))
}

/// Routes ISA interrupt `irq` to `handler(arg)` on the boot CPU, through
/// the MADT's overrides: a vector for it, and its I/O APIC input. Returns
/// the vector and the global system interrupt, or `None` if the input has
/// an interrupt already, no vector is free, or it could not be routed.
pub fn route_isa(irq: u8, handler: fn(usize), arg: usize) -> Option<(u32, u32)> {
    let madt = acpi::get().and_then(|acpi| acpi.madt.as_ref());
    if !apic::isa_input_free(madt, irq) {
        return None;
    }
    let (vector, _) = allocate(None, 0, handler, arg)?;
    let destination = smp::info(0).map_or(0, |cpu| cpu.hardware_id);
    let Some(gsi) = apic::route_isa(madt, irq, vector as u8, destination) else {
        free(vector);
        return None;
    };
    Some((vector, gsi))
}

/// Gives back a vector from [`allocate`]; behind an IOMMU that remaps
/// interrupts, its device can no longer raise it when this returns.
pub fn free(vector: u32) {
    let Some(index) = index_of(vector) else { return };
    iommu::unremap(vector as u8);
    HANDLERS[index].store(0, Ordering::Release);
    TAKEN.lock_irq()[index] = false;
}

fn index_of(vector: u32) -> Option<usize> {
    let index = vector.checked_sub(u32::from(FIRST))? as usize;
    (index < COUNT).then_some(index)
}

/// Interrupts vector `vector` delivered.
pub fn count(vector: u32) -> u64 {
    index_of(vector).map_or(0, |index| COUNTS[index].load(Ordering::Relaxed))
}

/// Called by the interrupt dispatcher for a device vector.
pub fn dispatch(vector: u8) {
    if let Some(index) = index_of(u32::from(vector)) {
        COUNTS[index].fetch_add(1, Ordering::Relaxed);
        let handler = HANDLERS[index].load(Ordering::Acquire);
        if handler != 0 {
            let arg = ARGS[index].load(Ordering::Relaxed);
            // SAFETY: only `allocate` stores non-zero values here, and it
            // stores a `fn(usize)`.
            let handler: fn(usize) = unsafe { core::mem::transmute::<usize, fn(usize)>(handler) };
            handler(arg);
        } else {
            radix_klog::tracepoint!("irq.device.unclaimed", vector);
        }
    }
    apic::end_of_interrupt();
}

/// Maps device registers uncached.
pub fn map(phys: u64, len: usize) -> Option<Mmio> {
    let virt = paging::try_map_physical(
        phys,
        len as u64,
        paging::Access::ReadWrite,
        paging::Cache::Uncached,
    )?;
    // SAFETY: `try_map_physical` mapped `len` bytes at `virt` uncached and
    // readable and writable, in the mapping window, where nothing else is
    // mapped, and device mappings are never undone.
    Some(unsafe { Mmio::new(virt, len) })
}

/// Whether a device answers on the PCI bus whose ECAM window starts at
/// `phys`, looked at through a mapping undone before it returns: asking
/// about every bus a segment decodes would otherwise keep a megabyte of
/// the window and its page tables for each bus with nothing on it.
pub fn pci_bus_answers(phys: u64) -> bool {
    let len = pci::BUS_SIZE;
    let Some(virt) = paging::try_map_physical(
        phys,
        len as u64,
        paging::Access::ReadOnly,
        paging::Cache::Uncached,
    ) else {
        return false;
    };
    let answers = pci::bus_answers(&mut |offset| {
        assert!(offset.is_multiple_of(4) && offset + 4 <= len, "{offset:#x} is outside a bus");
        // SAFETY: `virt` maps `len` bytes of configuration space uncached
        // until the unmap below, and the offset was checked to be within
        // them and aligned; configuration reads have no side effects.
        unsafe { core::ptr::read_volatile((virt + offset) as *const u32) }
    });
    paging::unmap_physical(virt, len);
    answers
}

fn release(_virt: usize, phys: u64, len: usize, tag: u32) {
    // The device lets go of them before anything else can have them.
    if let Some(source) = iommu::untag(tag) {
        iommu::unmap(source, &[(phys, len as u32)]);
    }
    memory::free_pages(phys, (len as u64).div_ceil(PAGE), Owner::Kernel);
}

/// Allocates zeroed, physically contiguous memory for DMA by `source`,
/// which reaches it behind an IOMMU until it is given back.
pub fn alloc_dma(source: Address, pages: usize, below_4g: bool) -> Option<Dma> {
    let pages = pages.max(1) as u64;
    let phys = memory::alloc_pages(pages, below_4g, Owner::Kernel)?;
    let len = pages * PAGE;
    let tag = if iommu::active() {
        if !iommu::map_range(source, phys, len) {
            memory::free_pages(phys, pages, Owner::Kernel);
            return None;
        }
        iommu::tag(source)
    } else {
        0
    };
    let virt = memory::phys_to_virt(phys);
    // SAFETY: the frame allocator gave these pages to us alone, zeroed;
    // the direct map maps all RAM writable at `phys_to_virt`, and the
    // block is contiguous. `release` gives them back exactly once.
    Some(unsafe { Dma::new(virt, phys, len as usize, tag, release) })
}

fn release_cache_page(_virt: usize, phys: u64) {
    memory::free_pages(phys, 1, Owner::PageCache);
}

/// Allocates a zeroed page for the page cache, with an allocation that may
/// sleep, so that it never takes the reserves and runs reclaim first.
pub fn alloc_cache_page() -> Option<Page> {
    Some(cache_page(FRAMES.alloc(0, Flags::MAY_SLEEP.zeroed(), Owner::PageCache).ok()?))
}

/// [`radix_hal::Devices::alloc_spare_page`].
pub fn alloc_spare_page() -> Option<Page> {
    let flags = Flags::MAY_SLEEP;
    Some(cache_page(FRAMES.alloc_unreclaimed(flags, Owner::PageCache, false).ok()?))
}

/// The frame at `phys`, just allocated, as a page of the cache.
fn cache_page(phys: u64) -> Page {
    let virt = memory::phys_to_virt(phys);
    // SAFETY: the frame allocator gave this frame to our caller alone; the
    // direct map maps all RAM writable at `phys_to_virt`, and
    // `release_cache_page` gives it back exactly once, when the `Page` is
    // dropped.
    unsafe { Page::new(virt, phys, release_cache_page) }
}
