// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Memory a PCI device reads and writes by itself, from the firmware's PCI
//! I/O protocol (UEFI 2.10, 14.4: `AllocateBuffer`, `Map`, `Unmap`,
//! `FreeBuffer`), handed out as the [`radix_hw::Dma`] the kernel's drivers
//! take, so the boot manager drives a device with the kernel's own driver
//! (design 1.2 step 1c, 3.1).
//!
//! `Map` gives the address the device uses, which is not the processor's
//! where the firmware keeps devices out of memory with an IOMMU (its
//! pre-boot DMA protection): the device is given that one. The buffers
//! are below 4 GiB, since nothing here lets a device use dual address
//! cycles, which HD Audio controllers without 64-bit addressing need.
//!
//! A [`radix_hw::Dma`] gives its memory back through a plain function and a
//! tag. The tag is a slot of [`SLOTS`], which keeps the protocol, the
//! mapping and the page count to undo; a release after boot services ended
//! does nothing, since the memory was the firmware's and the kernel has it.

use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

use r_efi::base::Status;
use r_efi::protocols::pci_io;
use r_efi::system::{ALLOCATE_ANY_PAGES, BOOT_SERVICES_DATA};
use radix_hw::Dma;

use crate::Result;
use crate::firmware::{active_boot_services, check};
use crate::memory::PAGE_SIZE;
use crate::pci::Device;

/// How many buffers may be out at once: an HD Audio controller takes
/// three (its two command rings and one stream's).
const SLOTS: usize = 8;

/// What undoes one buffer.
struct Slot {
    /// The protocol that gave it; null when the slot is free.
    protocol: AtomicPtr<pci_io::Protocol>,
    /// `Map`'s mapping.
    mapping: AtomicPtr<c_void>,
    /// Its pages.
    pages: AtomicUsize,
}

static TABLE: [Slot; SLOTS] = [const {
    Slot {
        protocol: AtomicPtr::new(ptr::null_mut()),
        mapping: AtomicPtr::new(ptr::null_mut()),
        pages: AtomicUsize::new(0),
    }
}; SLOTS];

/// `pages` zeroed pages that `device` reads and writes by itself, below
/// 4 GiB, mapped for it until the value is dropped.
///
/// # Errors
///
/// The firmware's status; `EFI_OUT_OF_RESOURCES` when every slot is taken
/// or `Map` maps less than the whole buffer.
pub fn allocate(device: &Device<'_>, pages: usize) -> Result<Dma> {
    let length = pages.checked_mul(PAGE_SIZE).ok_or(Status::OUT_OF_RESOURCES)?;
    if pages == 0 || u32::try_from(length).is_err() {
        return Err(Status::OUT_OF_RESOURCES);
    }
    let protocol = device.protocol().as_ptr();
    let tag = TABLE
        .iter()
        .position(|slot| {
            slot.protocol
                .compare_exchange(ptr::null_mut(), protocol, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
        })
        .ok_or(Status::OUT_OF_RESOURCES)?;
    let slot = &TABLE[tag];
    let given = u32::try_from(tag)
        .map_err(|_| Status::OUT_OF_RESOURCES)
        .and_then(|tag| give(protocol, pages, length).map(|given| (tag, given)));
    match given {
        Ok((tag, (host, address, mapping))) => {
            slot.mapping.store(mapping, Ordering::Release);
            slot.pages.store(pages, Ordering::Release);
            // SAFETY: `host` is `length` bytes the firmware gave this
            // program alone, identity mapped while boot services run and
            // zeroed by `give`; `address` is where the device reaches the
            // same bytes, as `Map` mapped them whole and contiguous for a
            // common buffer; `release` gives them back with the tag's slot.
            Ok(unsafe { Dma::new(host as usize, address, length, tag, release) })
        }
        Err(status) => {
            slot.protocol.store(ptr::null_mut(), Ordering::Release);
            Err(status)
        }
    }
}

/// Allocates and maps `pages` for the device of `protocol`, and zeroes
/// them: the processor's address, the device's, and the mapping.
fn give(
    protocol: *mut pci_io::Protocol,
    pages: usize,
    length: usize,
) -> Result<(*mut c_void, u64, *mut c_void)> {
    let mut host: *mut c_void = ptr::null_mut();
    // SAFETY: `protocol` is the device's PCI I/O protocol while boot
    // services run; AllocateBuffer writes the buffer's address into
    // `host`, and takes no memory attributes here.
    let status = unsafe {
        ((*protocol).allocate_buffer)(
            protocol,
            ALLOCATE_ANY_PAGES,
            BOOT_SERVICES_DATA,
            pages,
            &raw mut host,
            0,
        )
    };
    check(status)?;
    if host.is_null() {
        return Err(Status::OUT_OF_RESOURCES);
    }
    // SAFETY: AllocateBuffer gave `pages` whole pages at `host`, identity
    // mapped, which nothing else uses.
    unsafe { ptr::write_bytes(host.cast::<u8>(), 0, length) };
    let mut mapped = length;
    let mut address: r_efi::base::PhysicalAddress = 0;
    let mut mapping: *mut c_void = ptr::null_mut();
    // SAFETY: Map maps `mapped` bytes at `host` for the device as a common
    // buffer, writing how many it mapped, the device's address and the
    // mapping's handle.
    let status = unsafe {
        ((*protocol).map)(
            protocol,
            pci_io::OPERATION_BUS_MASTER_COMMON_BUFFER,
            host,
            &raw mut mapped,
            &raw mut address,
            &raw mut mapping,
        )
    };
    let mapped_whole = !status.is_error() && mapped == length;
    if !mapped_whole {
        if !status.is_error() {
            // SAFETY: `mapping` is the one Map just made.
            let _ = unsafe { ((*protocol).unmap)(protocol, mapping) };
        }
        // SAFETY: `host` is the buffer AllocateBuffer gave, of `pages`.
        let _ = unsafe { ((*protocol).free_buffer)(protocol, pages, host) };
        check(status)?;
        return Err(Status::OUT_OF_RESOURCES);
    }
    Ok((host, address, mapping))
}

/// Gives back the buffer of slot `tag`: [`radix_hw::Release`].
fn release(virt: usize, _device_address: u64, _length: usize, tag: u32) {
    let Some(slot) = usize::try_from(tag).ok().and_then(|tag| TABLE.get(tag)) else { return };
    let protocol = slot.protocol.swap(ptr::null_mut(), Ordering::AcqRel);
    let mapping = slot.mapping.swap(ptr::null_mut(), Ordering::AcqRel);
    let pages = slot.pages.swap(0, Ordering::AcqRel);
    if protocol.is_null() || active_boot_services().is_none() {
        return;
    }
    // SAFETY: the slot held the protocol, mapping and pages `allocate`
    // made this buffer with, taken out of it above so they are undone
    // once; boot services still run, so the protocol is there.
    unsafe {
        let _ = ((*protocol).unmap)(protocol, mapping);
        let _ = ((*protocol).free_buffer)(protocol, pages, virt as *mut c_void);
    }
}
