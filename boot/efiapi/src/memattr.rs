// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Memory Attribute protocol (UEFI 2.10, 38.1), where the firmware
//! offers it.
//!
//! A firmware that enforces no-execute on data pages maps the page that
//! holds the hand-off's code non-executable until its attribute is cleared
//! here; [`handoff::prepare`](crate::handoff::prepare) clears it, then
//! marks the page read-only once the code is written, as Linux's EFI stub
//! does for its own code.

use core::marker::PhantomData;
use core::ptr::NonNull;

use r_efi::protocols::memory_attribute::{self, Protocol};
use r_efi::system::{MEMORY_RO, MEMORY_XP};

use crate::firmware::{check, locate_protocol};
use crate::{Firmware, Result};

/// The range may not be executed.
pub const NO_EXECUTE: u64 = MEMORY_XP;

/// The range may not be written.
pub const READ_ONLY: u64 = MEMORY_RO;

/// The firmware's memory attributes.
pub struct MemoryAttributes<'fw> {
    protocol: NonNull<Protocol>,
    firmware: PhantomData<&'fw Firmware>,
}

impl<'fw> MemoryAttributes<'fw> {
    /// The protocol, if the firmware offers it.
    pub fn open(firmware: &'fw Firmware) -> Option<MemoryAttributes<'fw>> {
        let protocol = locate_protocol(firmware, &memory_attribute::PROTOCOL_GUID).ok()?;
        Some(MemoryAttributes { protocol, firmware: PhantomData })
    }

    /// The same protocol without the borrow of the firmware, for a value
    /// that outlives it and checks that boot services still run before it
    /// calls (the hand-off's drop).
    pub(crate) fn detach(self) -> MemoryAttributes<'static> {
        MemoryAttributes { protocol: self.protocol, firmware: PhantomData }
    }

    /// The attributes of the `bytes` bytes at `address`, which must have
    /// the same ones all through.
    ///
    /// # Errors
    ///
    /// The firmware's status: `EFI_NO_MAPPING` for a range with several.
    pub fn get(&self, address: u64, bytes: u64) -> Result<u64> {
        let mut attributes = 0;
        // SAFETY: GetMemoryAttributes writes the attributes of the range.
        let status = unsafe {
            (self.protocol.as_ref().get_memory_attributes)(
                self.protocol.as_ptr(),
                address,
                bytes,
                &raw mut attributes,
            )
        };
        check(status)?;
        Ok(attributes)
    }

    /// Sets `attributes` on the `bytes` bytes at `address`, which are whole
    /// pages, and leaves the other attributes.
    ///
    /// # Errors
    ///
    /// The firmware's status: `EFI_UNSUPPORTED` for an attribute the range
    /// cannot have.
    pub fn set(&self, address: u64, bytes: u64, attributes: u64) -> Result<()> {
        // SAFETY: SetMemoryAttributes takes a range and attribute bits.
        let status = unsafe {
            (self.protocol.as_ref().set_memory_attributes)(
                self.protocol.as_ptr(),
                address,
                bytes,
                attributes,
            )
        };
        check(status)
    }

    /// Clears `attributes` from the `bytes` bytes at `address`, which are
    /// whole pages, and leaves the other attributes.
    ///
    /// # Errors
    ///
    /// As [`MemoryAttributes::set`].
    pub fn clear(&self, address: u64, bytes: u64, attributes: u64) -> Result<()> {
        // SAFETY: ClearMemoryAttributes takes a range and attribute bits.
        let status = unsafe {
            (self.protocol.as_ref().clear_memory_attributes)(
                self.protocol.as_ptr(),
                address,
                bytes,
                attributes,
            )
        };
        check(status)
    }
}
