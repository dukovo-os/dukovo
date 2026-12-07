// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pages and the memory map: `AllocatePages`, `FreePages` and
//! `GetMemoryMap` (UEFI 2.10, 7.2).
//!
//! The stub takes the kernel's range, the staged kernel, the modules, the
//! boot information and the hand-off's tables here, all before boot
//! services end. [`Pages`] owns what it allocated and frees it on drop;
//! [`Pages::keep`] gives up the ownership for pages that must survive
//! [`Firmware::exit_boot_services`], and [`free_pages`] frees them again
//! when a start fails first. The firmware's memory is identity mapped, so a
//! page's address is also where its bytes can be read and written.

use core::ptr;
use core::slice;

use r_efi::base::Status;
use r_efi::system::{
    ALLOCATE_ADDRESS, ALLOCATE_ANY_PAGES, ALLOCATE_MAX_ADDRESS, BootServices, MemoryDescriptor,
};

use crate::firmware::{active_boot_services, boot, check};
use crate::{Firmware, Result};

/// The size of a page, for `AllocatePages` and in the memory map.
pub const PAGE_SIZE: usize = 4096;

/// What a range of memory is used for (UEFI 2.10, table 7.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryType(pub u32);

impl MemoryType {
    /// `EfiLoaderCode`: code of a loaded image.
    pub const LOADER_CODE: MemoryType = MemoryType(r_efi::system::LOADER_CODE);
    /// `EfiLoaderData`: data of a loaded image, and what the pool gives.
    pub const LOADER_DATA: MemoryType = MemoryType(r_efi::system::LOADER_DATA);
    /// `EfiBootServicesCode`: free once boot services end.
    pub const BOOT_SERVICES_CODE: MemoryType = MemoryType(r_efi::system::BOOT_SERVICES_CODE);
    /// `EfiBootServicesData`: free once boot services end.
    pub const BOOT_SERVICES_DATA: MemoryType = MemoryType(r_efi::system::BOOT_SERVICES_DATA);
    /// `EfiRuntimeServicesCode`: the firmware keeps it.
    pub const RUNTIME_SERVICES_CODE: MemoryType = MemoryType(r_efi::system::RUNTIME_SERVICES_CODE);
    /// `EfiRuntimeServicesData`: the firmware keeps it.
    pub const RUNTIME_SERVICES_DATA: MemoryType = MemoryType(r_efi::system::RUNTIME_SERVICES_DATA);
    /// `EfiConventionalMemory`: free.
    pub const CONVENTIONAL: MemoryType = MemoryType(r_efi::system::CONVENTIONAL_MEMORY);
    /// `EfiUnusableMemory`: memory with errors.
    pub const UNUSABLE: MemoryType = MemoryType(r_efi::system::UNUSABLE_MEMORY);
    /// `EfiACPIReclaimMemory`: ACPI tables, free for the system to take.
    pub const ACPI_RECLAIM: MemoryType = MemoryType(r_efi::system::ACPI_RECLAIM_MEMORY);
    /// `EfiACPIMemoryNVS`: the firmware keeps it.
    pub const ACPI_NVS: MemoryType = MemoryType(r_efi::system::ACPI_MEMORY_NVS);
    /// `EfiMemoryMappedIO`: device registers.
    pub const MEMORY_MAPPED_IO: MemoryType = MemoryType(r_efi::system::MEMORY_MAPPED_IO);
    /// `EfiMemoryMappedIOPortSpace`: port space the firmware maps.
    pub const MEMORY_MAPPED_IO_PORT_SPACE: MemoryType =
        MemoryType(r_efi::system::MEMORY_MAPPED_IO_PORT_SPACE);
    /// `EfiPalCode`: the firmware keeps it.
    pub const PAL_CODE: MemoryType = MemoryType(r_efi::system::PAL_CODE);
    /// `EfiPersistentMemory`: memory that keeps its contents.
    pub const PERSISTENT: MemoryType = MemoryType(r_efi::system::PERSISTENT_MEMORY);
}

/// Where `AllocatePages` may put the pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Anywhere the firmware chooses.
    Anywhere,
    /// Anywhere whose last byte is at or below the address: `Below(0xFFFF_FFFF)`
    /// is the first 4 GiB, where the kernel's 32-bit entry can reach.
    Below(u64),
    /// Exactly at the address, which must be page aligned.
    At(u64),
}

/// Pages the firmware allocated, which this value frees when it is
/// dropped, unless [`Pages::keep`] gave them up first.
pub struct Pages<'fw> {
    firmware: &'fw Firmware,
    address: u64,
    count: usize,
}

/// Pages that [`Pages::keep`] gave up: still allocated, no longer owned by
/// a value that borrows the firmware, so they can outlive
/// [`Firmware::exit_boot_services`]. Whoever holds one frees it with
/// [`free_pages`] if the start fails before boot services end.
#[derive(Debug)]
pub struct Kept {
    address: u64,
    count: usize,
}

/// Allocates `count` pages of `kind` at `placement`. The pages are zeroed,
/// since the firmware leaves their contents as they were.
///
/// # Errors
///
/// The firmware's status: `EFI_OUT_OF_RESOURCES` when no range fits and
/// `EFI_NOT_FOUND` when the pages asked for at an address are not free.
pub fn allocate_pages<'fw>(
    firmware: &'fw Firmware,
    count: usize,
    kind: MemoryType,
    placement: Placement,
) -> Result<Pages<'fw>> {
    let (how, mut address) = match placement {
        Placement::Anywhere => (ALLOCATE_ANY_PAGES, 0),
        Placement::Below(limit) => (ALLOCATE_MAX_ADDRESS, limit),
        Placement::At(start) => (ALLOCATE_ADDRESS, start),
    };
    // SAFETY: AllocatePages reads and writes `address` as the placement
    // asks and writes nothing else.
    let status = unsafe { (boot(firmware).allocate_pages)(how, kind.0, count, &raw mut address) };
    check(status)?;
    let bytes = count * PAGE_SIZE;
    // SAFETY: the firmware gave `bytes` bytes at `address`, identity mapped
    // and not in use by anything else.
    unsafe { ptr::write_bytes(ptr::with_exposed_provenance_mut::<u8>(address as usize), 0, bytes) };
    Ok(Pages { firmware, address, count })
}

/// Frees pages [`Pages::keep`] gave up.
///
/// # Errors
///
/// The firmware's status, `EFI_NOT_FOUND` for pages it does not know.
// The pages are taken by value so that the same ones cannot be freed twice.
#[allow(clippy::needless_pass_by_value)]
pub fn free_pages(firmware: &Firmware, pages: Kept) -> Result<()> {
    release(boot(firmware), pages.address, pages.count)
}

/// Frees `count` pages at `address` through `boot`.
fn release(boot: &BootServices, address: u64, count: usize) -> Result<()> {
    // SAFETY: FreePages takes the address and count of an allocation.
    let status = unsafe { (boot.free_pages)(address, count) };
    check(status)
}

impl Kept {
    /// The address of the first page.
    pub fn address(&self) -> u64 {
        self.address
    }

    /// The number of pages.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The pages' bytes.
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the pages stay allocated while this value lives: only
        // `free_pages`, which consumes it, gives them back, and after boot
        // services end nothing else owns them. They are identity mapped and
        // `count * PAGE_SIZE` bytes long, and a `Kept` is never copied, so
        // the borrow of `self` is the only way to them.
        unsafe {
            slice::from_raw_parts(
                ptr::with_exposed_provenance::<u8>(self.address as usize),
                self.count * PAGE_SIZE,
            )
        }
    }

    /// The pages' bytes, to write: the stub fills the boot information
    /// here after boot services end, when no [`Pages`] can be held.
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as `bytes`, and `self` is borrowed mutably, so no other
        // reference to the pages exists.
        unsafe {
            slice::from_raw_parts_mut(
                ptr::with_exposed_provenance_mut::<u8>(self.address as usize),
                self.count * PAGE_SIZE,
            )
        }
    }

    /// Frees the pages if boot services still run, and does nothing after
    /// they ended, when the pages belong to the kernel. For the drop of a
    /// value that holds pages without a borrow of the firmware.
    pub(crate) fn release_if_running(&self) {
        if let Some(boot) = active_boot_services() {
            // Pages that cannot be freed stay allocated until the kernel
            // starts; a drop has no way to say so.
            let _ = release(boot, self.address, self.count);
        }
    }
}

impl Pages<'_> {
    /// The address of the first page.
    pub fn address(&self) -> u64 {
        self.address
    }

    /// The number of pages.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The pages' bytes.
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the pages are owned by `self`, identity mapped, zeroed
        // when allocated and `count * PAGE_SIZE` bytes long.
        unsafe {
            slice::from_raw_parts(
                ptr::with_exposed_provenance::<u8>(self.address as usize),
                self.count * PAGE_SIZE,
            )
        }
    }

    /// The pages' bytes, to write.
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as `bytes`, and `self` is borrowed mutably, so no other
        // reference to the pages exists.
        unsafe {
            slice::from_raw_parts_mut(
                ptr::with_exposed_provenance_mut::<u8>(self.address as usize),
                self.count * PAGE_SIZE,
            )
        }
    }

    /// Gives up the ownership: the pages stay allocated when this value
    /// goes, and the returned [`Kept`] says where they are.
    pub fn keep(self) -> Kept {
        let kept = Kept { address: self.address, count: self.count };
        core::mem::forget(self);
        kept
    }
}

impl Drop for Pages<'_> {
    fn drop(&mut self) {
        // Pages that cannot be freed stay allocated until the kernel
        // starts; a drop has no way to say so.
        let _ = release(boot(self.firmware), self.address, self.count);
    }
}

/// One range of the memory map, as the firmware describes it (UEFI 2.10,
/// 7.2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    /// What the range is used for.
    pub memory_type: MemoryType,
    /// The physical address of its first byte.
    pub physical_start: u64,
    /// Its length in pages of 4096 bytes.
    pub pages: u64,
    /// What the range supports, as the specification's `EFI_MEMORY_*` bits.
    pub attributes: u64,
}

/// The firmware's memory map, read into a buffer the caller sized.
pub struct MemoryMap<'buffer> {
    bytes: &'buffer [u8],
    descriptor_size: usize,
    descriptor_version: u32,
    key: usize,
}

/// The size of the descriptor in UEFI 2.10, which the fields we read lie in.
const DESCRIPTOR_FIELDS_SIZE: usize = size_of::<MemoryDescriptor>();

impl MemoryMap<'_> {
    /// The ranges, in the firmware's order.
    pub fn descriptors(&self) -> impl Iterator<Item = Descriptor> + '_ {
        self.bytes.chunks_exact(self.descriptor_size).map(|chunk| {
            let word = |at: usize| {
                let mut bytes = [0; 8];
                bytes.copy_from_slice(&chunk[at..at + 8]);
                u64::from_ne_bytes(bytes)
            };
            let mut kind = [0; 4];
            kind.copy_from_slice(&chunk[..4]);
            Descriptor {
                memory_type: MemoryType(u32::from_ne_bytes(kind)),
                physical_start: word(8),
                pages: word(24),
                attributes: word(32),
            }
        })
    }

    /// The descriptors as the firmware wrote them, for the kernel's own
    /// parser, which reads them by [`MemoryMap::descriptor_size`].
    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }

    /// The distance between two descriptors, which may be more than the
    /// specification's 40 bytes.
    pub fn descriptor_size(&self) -> usize {
        self.descriptor_size
    }

    /// The version of the descriptor layout.
    pub fn descriptor_version(&self) -> u32 {
        self.descriptor_version
    }

    /// The key [`Firmware::exit_boot_services`] checks.
    pub(crate) fn key(&self) -> usize {
        self.key
    }
}

/// The size in bytes the memory map needs now. Allocating the buffer can
/// itself add a descriptor, so the caller adds room for a few more.
///
/// # Errors
///
/// The firmware's status, which is never `EFI_BUFFER_TOO_SMALL` here: that
/// is the answer this call asks for.
pub fn map_size(firmware: &Firmware) -> Result<usize> {
    let mut size = 0;
    let mut key = 0;
    let mut descriptor_size = 0;
    let mut descriptor_version = 0;
    // SAFETY: a size of 0 with no buffer asks only for the size needed.
    let status = unsafe {
        (boot(firmware).get_memory_map)(
            &raw mut size,
            ptr::null_mut(),
            &raw mut key,
            &raw mut descriptor_size,
            &raw mut descriptor_version,
        )
    };
    if status == Status::BUFFER_TOO_SMALL {
        return Ok(size);
    }
    check(status)?;
    Ok(size)
}

/// Reads the memory map into `buffer`, from its first 8-byte aligned byte
/// (the descriptors hold 64-bit fields), and returns the ranges in it.
///
/// # Errors
///
/// The firmware's status: `EFI_BUFFER_TOO_SMALL` when the buffer does not
/// hold the map, in which case [`map_size`] says how much it needs.
pub fn memory_map<'buffer>(
    firmware: &Firmware,
    buffer: &'buffer mut [u8],
) -> Result<MemoryMap<'buffer>> {
    let skip = buffer.as_mut_ptr().align_offset(8).min(buffer.len());
    let buffer = &mut buffer[skip..];
    let mut size = buffer.len();
    let mut key = 0;
    let mut descriptor_size = 0;
    let mut descriptor_version = 0;
    // SAFETY: GetMemoryMap writes at most `size` bytes into the buffer, at
    // an 8-byte aligned address, and the other values.
    let status = unsafe {
        (boot(firmware).get_memory_map)(
            &raw mut size,
            buffer.as_mut_ptr().cast(),
            &raw mut key,
            &raw mut descriptor_size,
            &raw mut descriptor_version,
        )
    };
    check(status)?;
    if descriptor_size < DESCRIPTOR_FIELDS_SIZE {
        return Err(Status::PROTOCOL_ERROR);
    }
    Ok(MemoryMap { bytes: &buffer[..size], descriptor_size, descriptor_version, key })
}
