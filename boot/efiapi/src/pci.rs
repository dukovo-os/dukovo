// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! PCI: the root bridges' I/O ports and the PCI devices' own spaces (UEFI
//! 2.10, 14.2 and 14.4).
//!
//! The boot manager drives a serial port without a console of its own
//! here (design 3.6.7): a legacy port such as COM1 at 0x3F8 through a root
//! bridge's I/O space, and a PCI UART (the one in Intel AMT's
//! Serial-over-LAN) through the PCI I/O protocol of its device, found by
//! [`Device::location`] and reached at an offset of one of its BARs.
//! A BAR of the other kind than the call asks for answers
//! `EFI_UNSUPPORTED`, so a caller that does not know the kind tries
//! [`Device::io_read`] and then [`Device::mem_read`].

use alloc::vec::Vec;
use core::marker::PhantomData;
use core::ptr::NonNull;

use r_efi::protocols::pci_io::{self, WIDTH_UINT8};

use crate::firmware::{Handle, check, locate_handles, open_protocol};
use crate::protocols::pci_root_bridge_io::{self, WIDTH_UINT8 as ROOT_BRIDGE_UINT8};
use crate::{Firmware, Result};

/// A PCI root bridge, which decodes a range of the machine's I/O ports.
pub struct RootBridge<'fw> {
    protocol: NonNull<pci_root_bridge_io::Protocol>,
    firmware: PhantomData<&'fw Firmware>,
}

/// A PCI device.
pub struct Device<'fw> {
    protocol: NonNull<pci_io::Protocol>,
    firmware: PhantomData<&'fw Firmware>,
}

/// Where a PCI device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    /// The PCI segment, 0 on a machine with one.
    pub segment: usize,
    /// The bus number.
    pub bus: usize,
    /// The device number on the bus.
    pub device: usize,
    /// The function number of the device.
    pub function: usize,
}

/// Every PCI root bridge. A bridge answers `EFI_UNSUPPORTED` for a port it
/// does not decode, so the caller tries each until one answers.
///
/// # Errors
///
/// The firmware's status.
pub fn root_bridges(firmware: &Firmware) -> Result<Vec<RootBridge<'_>>> {
    locate_handles(firmware, &pci_root_bridge_io::PROTOCOL_GUID)?
        .into_iter()
        .map(|handle| {
            open_protocol(firmware, handle, &pci_root_bridge_io::PROTOCOL_GUID)
                .map(|protocol| RootBridge { protocol, firmware: PhantomData })
        })
        .collect()
}

/// Every PCI device the firmware has a PCI I/O protocol for.
///
/// # Errors
///
/// The firmware's status.
pub fn devices(firmware: &Firmware) -> Result<Vec<Device<'_>>> {
    locate_handles(firmware, &pci_io::PROTOCOL_GUID)?
        .into_iter()
        .map(|handle| {
            open_protocol(firmware, handle, &pci_io::PROTOCOL_GUID)
                .map(|protocol| Device { protocol, firmware: PhantomData })
        })
        .collect()
}

/// The base class of a mass storage controller (PCI Code and ID
/// Assignment, 1.2): SATA, NVMe, SAS and the rest.
const MASS_STORAGE: u8 = 0x01;

/// The offset of the base class in a device's configuration space.
const BASE_CLASS: u32 = 0x0B;

/// The handle of every PCI mass storage controller: the controllers the
/// machine's disks hang from.
///
/// # Errors
///
/// The firmware's status.
pub(crate) fn storage_controllers(firmware: &Firmware) -> Result<Vec<Handle>> {
    let handles = locate_handles(firmware, &pci_io::PROTOCOL_GUID)?;
    Ok(handles
        .into_iter()
        .filter(|&handle| {
            open_protocol(firmware, handle, &pci_io::PROTOCOL_GUID)
                .map(|protocol| Device { protocol, firmware: PhantomData })
                .and_then(|device| device.config_read(BASE_CLASS))
                .is_ok_and(|class| class == MASS_STORAGE)
        })
        .collect())
}

impl RootBridge<'_> {
    /// Reads the byte at I/O port `port`.
    ///
    /// # Errors
    ///
    /// The firmware's status: `EFI_UNSUPPORTED` for a port the bridge does
    /// not decode.
    pub fn io_read(&self, port: u16) -> Result<u8> {
        let mut value = 0u8;
        // SAFETY: Io.Read writes one byte into `value`.
        let status = unsafe {
            (self.protocol.as_ref().io.read)(
                self.protocol.as_ptr(),
                ROOT_BRIDGE_UINT8,
                u64::from(port),
                1,
                (&raw mut value).cast(),
            )
        };
        check(status)?;
        Ok(value)
    }

    /// Writes `value` to I/O port `port`.
    ///
    /// # Errors
    ///
    /// As [`RootBridge::io_read`].
    pub fn io_write(&self, port: u16, value: u8) -> Result<()> {
        let mut value = value;
        // SAFETY: Io.Write reads one byte from `value`.
        let status = unsafe {
            (self.protocol.as_ref().io.write)(
                self.protocol.as_ptr(),
                ROOT_BRIDGE_UINT8,
                u64::from(port),
                1,
                (&raw mut value).cast(),
            )
        };
        check(status)
    }
}

impl Device<'_> {
    /// The device's segment, bus, device and function numbers.
    ///
    /// # Errors
    ///
    /// The firmware's status.
    pub fn location(&self) -> Result<Location> {
        let (mut segment, mut bus, mut device, mut function) = (0, 0, 0, 0);
        // SAFETY: GetLocation writes the four numbers.
        let status = unsafe {
            (self.protocol.as_ref().get_location)(
                self.protocol.as_ptr(),
                &raw mut segment,
                &raw mut bus,
                &raw mut device,
                &raw mut function,
            )
        };
        check(status)?;
        Ok(Location { segment, bus, device, function })
    }

    /// Reads the byte at `offset` of the device's configuration space.
    fn config_read(&self, offset: u32) -> Result<u8> {
        let mut value = 0u8;
        // SAFETY: Pci.Read writes one byte into `value`.
        let status = unsafe {
            (self.protocol.as_ref().pci.read)(
                self.protocol.as_ptr(),
                WIDTH_UINT8,
                offset,
                1,
                (&raw mut value).cast(),
            )
        };
        check(status)?;
        Ok(value)
    }

    /// Reads the byte at `offset` of the I/O space of BAR `bar`.
    ///
    /// # Errors
    ///
    /// The firmware's status: `EFI_UNSUPPORTED` when the BAR is not an I/O
    /// BAR.
    pub fn io_read(&self, bar: u8, offset: u64) -> Result<u8> {
        let mut value = 0u8;
        // SAFETY: Io.Read writes one byte into `value`.
        let status = unsafe {
            (self.protocol.as_ref().io.read)(
                self.protocol.as_ptr(),
                WIDTH_UINT8,
                bar,
                offset,
                1,
                (&raw mut value).cast(),
            )
        };
        check(status)?;
        Ok(value)
    }

    /// Writes `value` at `offset` of the I/O space of BAR `bar`.
    ///
    /// # Errors
    ///
    /// As [`Device::io_read`].
    pub fn io_write(&self, bar: u8, offset: u64, value: u8) -> Result<()> {
        let mut value = value;
        // SAFETY: Io.Write reads one byte from `value`.
        let status = unsafe {
            (self.protocol.as_ref().io.write)(
                self.protocol.as_ptr(),
                WIDTH_UINT8,
                bar,
                offset,
                1,
                (&raw mut value).cast(),
            )
        };
        check(status)
    }

    /// Reads the byte at `offset` of the memory space of BAR `bar`.
    ///
    /// # Errors
    ///
    /// The firmware's status: `EFI_UNSUPPORTED` when the BAR is not a
    /// memory BAR.
    pub fn mem_read(&self, bar: u8, offset: u64) -> Result<u8> {
        let mut value = 0u8;
        // SAFETY: Mem.Read writes one byte into `value`.
        let status = unsafe {
            (self.protocol.as_ref().mem.read)(
                self.protocol.as_ptr(),
                WIDTH_UINT8,
                bar,
                offset,
                1,
                (&raw mut value).cast(),
            )
        };
        check(status)?;
        Ok(value)
    }

    /// Writes `value` at `offset` of the memory space of BAR `bar`.
    ///
    /// # Errors
    ///
    /// As [`Device::mem_read`].
    pub fn mem_write(&self, bar: u8, offset: u64, value: u8) -> Result<()> {
        let mut value = value;
        // SAFETY: Mem.Write reads one byte from `value`.
        let status = unsafe {
            (self.protocol.as_ref().mem.write)(
                self.protocol.as_ptr(),
                WIDTH_UINT8,
                bar,
                offset,
                1,
                (&raw mut value).cast(),
            )
        };
        check(status)
    }
}
