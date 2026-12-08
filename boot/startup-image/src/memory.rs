// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of the firmware's memory the kernel's range needs, and whether the
//! stub may have it (ADR 0961).
//!
//! The stub copies the kernel to the addresses its ELF file names after boot
//! services end, over whatever the firmware left there. That is safe only for
//! memory nothing will read again: free memory, and the boot services' and
//! the loader's own, which become free at that moment. [`conventional_pieces`]
//! checks the kernel's range against the memory map and gives the free pieces,
//! which the stub then takes with `AllocatePages`, so that nothing it
//! allocates afterward lands there. Memory of any other type in the range
//! (runtime services, ACPI, reserved, memory-mapped I/O, persistent) stops the
//! start with [`Blocked`]'s message.
//!
//! The memory types are numbered as UEFI 2.10 numbers them, section 7.2,
//! `EFI_MEMORY_TYPE`. The boot test `boot-manager-memory` makes the firmware
//! put boot services' memory where the kernel goes.

use alloc::vec::Vec;
use core::fmt;
use core::ops::Range;

/// `EfiReservedMemoryType`: not usable.
pub const EFI_RESERVED_MEMORY_TYPE: u32 = 0;
/// `EfiLoaderCode`: code of the loader's own, such as the stub.
pub const EFI_LOADER_CODE: u32 = 1;
/// `EfiLoaderData`: data of the loader's own.
pub const EFI_LOADER_DATA: u32 = 2;
/// `EfiBootServicesCode`: code of the firmware's boot services.
pub const EFI_BOOT_SERVICES_CODE: u32 = 3;
/// `EfiBootServicesData`: data of the firmware's boot services.
pub const EFI_BOOT_SERVICES_DATA: u32 = 4;
/// `EfiRuntimeServicesCode`: code of the firmware's runtime services.
pub const EFI_RUNTIME_SERVICES_CODE: u32 = 5;
/// `EfiRuntimeServicesData`: data of the firmware's runtime services.
pub const EFI_RUNTIME_SERVICES_DATA: u32 = 6;
/// `EfiConventionalMemory`: free memory.
pub const EFI_CONVENTIONAL_MEMORY: u32 = 7;
/// `EfiUnusableMemory`: memory in which errors were detected.
pub const EFI_UNUSABLE_MEMORY: u32 = 8;
/// `EfiACPIReclaimMemory`: ACPI tables, free once the system has read them.
pub const EFI_ACPI_RECLAIM_MEMORY: u32 = 9;
/// `EfiACPIMemoryNVS`: memory the firmware keeps across sleep.
pub const EFI_ACPI_MEMORY_NVS: u32 = 10;
/// `EfiMemoryMappedIO`: device registers the runtime services use.
pub const EFI_MEMORY_MAPPED_IO: u32 = 11;
/// `EfiMemoryMappedIOPortSpace`: I/O ports the runtime services reach
/// through memory.
pub const EFI_MEMORY_MAPPED_IO_PORT_SPACE: u32 = 12;
/// `EfiPalCode`: processor code the firmware keeps (Itanium).
pub const EFI_PAL_CODE: u32 = 13;
/// `EfiPersistentMemory`: byte-addressable memory that keeps its contents.
pub const EFI_PERSISTENT_MEMORY: u32 = 14;
/// `EfiUnacceptedMemoryType`: memory a confidential guest has not accepted.
pub const EFI_UNACCEPTED_MEMORY_TYPE: u32 = 15;

/// Bytes in a page of the memory map: the map counts 4 KiB pages whatever the
/// processor's own.
const PAGE: u64 = 4096;

/// One descriptor of the firmware's memory map, with the fields this module
/// reads (`EFI_MEMORY_DESCRIPTOR`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    /// The memory's type, one of the `EFI_*` numbers above.
    pub kind: u32,
    /// Physical address of the first byte.
    pub start: u64,
    /// Length in 4 KiB pages.
    pub pages: u64,
}

/// A run of free memory the stub takes: `pages` pages from `start`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Physical address of the first byte.
    pub start: u64,
    /// Length in 4 KiB pages.
    pub pages: u64,
}

/// The first part of the kernel's range that cannot be loaded over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blocked {
    /// The memory's type, or `None` where the memory map has no descriptor.
    pub kind: Option<u32>,
    /// Physical address of the first byte.
    pub start: u64,
    /// Physical address after the last byte.
    pub end: u64,
}

impl fmt::Display for Blocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            Some(kind) => write!(
                f,
                "the firmware keeps memory at {:#x} to {:#x} that Dukovo's kernel needs (memory type {kind})",
                self.start, self.end
            ),
            None => write!(
                f,
                "the firmware has no memory at {:#x} to {:#x} that Dukovo's kernel needs",
                self.start, self.end
            ),
        }
    }
}

impl core::error::Error for Blocked {}

/// Whether the stub may load over memory of this type: free memory, and what
/// the firmware's boot services and the loader hold, which is free once boot
/// services end.
fn may_load_over(kind: u32) -> bool {
    matches!(
        kind,
        EFI_CONVENTIONAL_MEMORY
            | EFI_BOOT_SERVICES_CODE
            | EFI_BOOT_SERVICES_DATA
            | EFI_LOADER_CODE
            | EFI_LOADER_DATA
    )
}

/// The pieces of free memory the stub must take, for the kernel to be loaded
/// in `kernel` (physical addresses, rounded outward to whole pages).
///
/// Every part of the range must be memory of a type the stub may load over;
/// the descriptors need not be sorted. Where two descriptors cover the same
/// memory, the first by address counts.
///
/// # Errors
///
/// [`Blocked`], the lowest part of the range that is of another type or that
/// no descriptor covers.
pub fn conventional_pieces(
    descriptors: &[Descriptor],
    kernel: Range<u64>,
) -> Result<Vec<Piece>, Blocked> {
    let first_page = kernel.start & !(PAGE - 1);
    let end_page = kernel.end.saturating_add(PAGE - 1) & !(PAGE - 1);
    let wanted = first_page..end_page;
    let mut covering: Vec<(u64, u64, u32)> = descriptors
        .iter()
        .filter_map(|descriptor| {
            let end = descriptor.start.saturating_add(descriptor.pages.saturating_mul(PAGE));
            let (start, end) = (descriptor.start.max(wanted.start), end.min(wanted.end));
            (start < end).then_some((start, end, descriptor.kind))
        })
        .collect();
    covering.sort_by_key(|&(start, _, _)| start);

    let mut pieces = Vec::new();
    let mut reached = wanted.start;
    for (start, end, kind) in covering {
        if start > reached {
            return Err(Blocked { kind: None, start: reached, end: start });
        }
        if end <= reached {
            continue;
        }
        if !may_load_over(kind) {
            return Err(Blocked { kind: Some(kind), start: reached, end });
        }
        if kind == EFI_CONVENTIONAL_MEMORY {
            pieces.push(Piece { start: reached, pages: (end - reached) / PAGE });
        }
        reached = end;
    }
    if reached < wanted.end {
        return Err(Blocked { kind: None, start: reached, end: wanted.end });
    }
    Ok(pieces)
}

#[cfg(test)]
mod tests;
