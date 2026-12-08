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
//!
//! The boot menu's speech drives an HD Audio controller with the kernel's
//! own driver (design 1.2 step 1c, 3.1), which takes a device's registers
//! as a [`radix_hw::Mmio`] window ([`Device::registers`]) and its DMA
//! memory from [`crate::dma`]; it reads and writes the device's
//! configuration space ([`Device::config_read8`] and the others), turns on
//! its memory decoding and bus mastering for as long as it plays
//! ([`Device::enable`]), and leaves alone a controller that a firmware
//! driver of its own drives ([`Device::driven_by_firmware`]).

use alloc::vec::Vec;
use core::ffi::c_void;
use core::marker::PhantomData;
use core::ptr::{self, NonNull};

use r_efi::base::Status;
use r_efi::protocols::pci_io::{self, WIDTH_UINT8, WIDTH_UINT16, WIDTH_UINT32};
use r_efi::system::OPEN_PROTOCOL_BY_DRIVER;
use radix_hw::Mmio;

use crate::firmware::{boot, check, free_pool, locate_handles, open_protocol};
use crate::protocols::pci_root_bridge_io::{self, WIDTH_UINT8 as ROOT_BRIDGE_UINT8};
use crate::{Firmware, Handle, Result};

/// A PCI root bridge, which decodes a range of the machine's I/O ports.
pub struct RootBridge<'fw> {
    protocol: NonNull<pci_root_bridge_io::Protocol>,
    firmware: PhantomData<&'fw Firmware>,
}

/// A PCI device.
pub struct Device<'fw> {
    handle: Handle,
    protocol: NonNull<pci_io::Protocol>,
    firmware: PhantomData<&'fw Firmware>,
}

/// A device whose memory decoding and bus mastering [`Device::enable`]
/// turned on, set back to what they were when dropped.
pub struct Enabled<'fw> {
    device: Device<'fw>,
    before: pci_io::Attribute,
}

impl<'fw> Enabled<'fw> {
    /// The device.
    pub fn device(&self) -> &Device<'fw> {
        &self.device
    }
}

impl Drop for Enabled<'_> {
    fn drop(&mut self) {
        // A device left with its bus mastering on is one the kernel resets
        // as it finds it; nothing better can be done here.
        let _ = self.device.attributes(pci_io::ATTRIBUTE_OPERATION_SET, self.before);
    }
}

/// ACPI's QWORD Address Space Descriptor (ACPI 6.5, 6.4.3.5.1), which
/// `GetBarAttributes` gives for each range of a BAR: its tag, the length
/// that follows the first three bytes, the resource type of a memory
/// range, and where the range's minimum and length are.
const QWORD_DESCRIPTOR: u8 = 0x8a;
const QWORD_LENGTH: usize = 0x2b;
const MEMORY_RANGE: u8 = 0;
const RANGE_MINIMUM: usize = 14;
const RANGE_LENGTH: usize = 38;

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
            open_protocol(firmware, handle, &pci_io::PROTOCOL_GUID).map(|protocol| Device {
                handle,
                protocol,
                firmware: PhantomData,
            })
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
    Ok(devices(firmware)?
        .into_iter()
        .filter(|device| device.config_read8(BASE_CLASS).is_ok_and(|class| class == MASS_STORAGE))
        .map(|device| device.handle)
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

impl<'fw> Device<'fw> {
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

    /// Reads or writes one value of `N` bytes at `offset` of the device's
    /// configuration space, `value` in place.
    fn config<const N: usize>(&self, write: bool, offset: u32, value: &mut [u8; N]) -> Result<()> {
        let width = match N {
            1 => WIDTH_UINT8,
            2 => WIDTH_UINT16,
            _ => WIDTH_UINT32,
        };
        // SAFETY: the protocol pointer is the firmware's while boot
        // services run, which the borrow of `Firmware` keeps them doing.
        let access = &unsafe { self.protocol.as_ref() }.pci;
        let call = if write { access.write } else { access.read };
        // SAFETY: Pci.Read writes, and Pci.Write reads, one value of
        // `width`, which is `N` bytes: `value`.
        let status =
            unsafe { call(self.protocol.as_ptr(), width, offset, 1, value.as_mut_ptr().cast()) };
        check(status)
    }

    /// Reads the byte at `offset` of the configuration space.
    ///
    /// # Errors
    ///
    /// The firmware's status, `EFI_UNSUPPORTED` past the space's end.
    pub fn config_read8(&self, offset: u32) -> Result<u8> {
        let mut value = [0; 1];
        self.config(false, offset, &mut value)?;
        Ok(value[0])
    }

    /// Reads the 16 bits at `offset`, a multiple of 2.
    ///
    /// # Errors
    ///
    /// As [`Device::config_read8`].
    pub fn config_read16(&self, offset: u32) -> Result<u16> {
        let mut value = [0; 2];
        self.config(false, offset, &mut value)?;
        Ok(u16::from_le_bytes(value))
    }

    /// Reads the 32 bits at `offset`, a multiple of 4.
    ///
    /// # Errors
    ///
    /// As [`Device::config_read8`].
    pub fn config_read32(&self, offset: u32) -> Result<u32> {
        let mut value = [0; 4];
        self.config(false, offset, &mut value)?;
        Ok(u32::from_le_bytes(value))
    }

    /// Writes the byte at `offset` of the configuration space.
    ///
    /// # Errors
    ///
    /// As [`Device::config_read8`].
    pub fn config_write8(&self, offset: u32, value: u8) -> Result<()> {
        self.config(true, offset, &mut [value])
    }

    /// Writes the 16 bits at `offset`, a multiple of 2.
    ///
    /// # Errors
    ///
    /// As [`Device::config_read8`].
    pub fn config_write16(&self, offset: u32, value: u16) -> Result<()> {
        self.config(true, offset, &mut value.to_le_bytes())
    }

    /// Writes the 32 bits at `offset`, a multiple of 4.
    ///
    /// # Errors
    ///
    /// As [`Device::config_read8`].
    pub fn config_write32(&self, offset: u32, value: u32) -> Result<()> {
        self.config(true, offset, &mut value.to_le_bytes())
    }

    /// `Attributes(operation, attributes)`: what it gives back, for `GET`
    /// and `SUPPORTED`.
    fn attributes(
        &self,
        operation: pci_io::AttributeOperation,
        attributes: pci_io::Attribute,
    ) -> Result<pci_io::Attribute> {
        let mut result: pci_io::Attribute = 0;
        // SAFETY: Attributes writes the attributes into `result` for GET
        // and SUPPORTED, and ignores it for the others.
        let status = unsafe {
            (self.protocol.as_ref().attributes)(
                self.protocol.as_ptr(),
                operation,
                attributes,
                &raw mut result,
            )
        };
        check(status)?;
        Ok(result)
    }

    /// Turns on the device's memory decoding and bus mastering, as a
    /// driver must before it uses the device's registers and its DMA
    /// memory, until the value it gives back, which holds the device, is
    /// dropped.
    ///
    /// # Errors
    ///
    /// The firmware's status, or `EFI_UNSUPPORTED` when the device cannot
    /// do both.
    pub fn enable(self) -> Result<Enabled<'fw>> {
        let wanted = pci_io::ATTRIBUTE_MEMORY | pci_io::ATTRIBUTE_BUS_MASTER;
        let supported = self.attributes(pci_io::ATTRIBUTE_OPERATION_SUPPORTED, 0)?;
        if supported & wanted != wanted {
            return Err(Status::UNSUPPORTED);
        }
        let before = self.attributes(pci_io::ATTRIBUTE_OPERATION_GET, 0)?;
        self.attributes(pci_io::ATTRIBUTE_OPERATION_ENABLE, wanted)?;
        Ok(Enabled { device: self, before })
    }

    /// The address and length of memory BAR `bar`, from the resource
    /// descriptor `GetBarAttributes` gives; `None` for a BAR that is not
    /// memory, or that the descriptor does not describe as one range.
    ///
    /// # Errors
    ///
    /// The firmware's status: `EFI_UNSUPPORTED` for a BAR that is not
    /// there.
    pub fn memory_bar(&self, firmware: &Firmware, bar: u8) -> Result<Option<(u64, u64)>> {
        let mut resources: *mut c_void = ptr::null_mut();
        // SAFETY: GetBarAttributes writes a pool buffer of ACPI resource
        // descriptors, ending with an End Tag, into `resources`; with no
        // pointer for the supported attributes it writes none.
        let status = unsafe {
            (self.protocol.as_ref().get_bar_attributes)(
                self.protocol.as_ptr(),
                bar,
                ptr::null_mut(),
                &raw mut resources,
            )
        };
        check(status)?;
        if resources.is_null() {
            return Ok(None);
        }
        let start = resources.cast::<u8>().cast_const();
        // SAFETY: the buffer holds at least an End Tag, whose first byte
        // is this one.
        let tag = unsafe { start.read() };
        let range = (tag == QWORD_DESCRIPTOR).then(|| {
            // SAFETY: a QWORD Address Space Descriptor is whole in the
            // buffer: its tag byte, its two length bytes and the
            // `QWORD_LENGTH` bytes they count, which the length read first
            // confirms before the rest is read.
            let length = unsafe { ptr::read_unaligned(start.add(1).cast::<u16>()) };
            if usize::from(length) != QWORD_LENGTH {
                return None;
            }
            // SAFETY: as above; the descriptor is `3 + QWORD_LENGTH` bytes.
            let bytes = unsafe { core::slice::from_raw_parts(start, 3 + QWORD_LENGTH) };
            let word = |at: usize| {
                let mut value = [0; 8];
                value.copy_from_slice(&bytes[at..at + 8]);
                u64::from_le_bytes(value)
            };
            (bytes[3] == MEMORY_RANGE).then(|| (word(RANGE_MINIMUM), word(RANGE_LENGTH)))
        });
        free_pool(firmware, resources);
        Ok(range.flatten().filter(|&(_, length)| length > 0))
    }

    /// The registers of memory BAR `bar`, as the window the kernel's
    /// drivers take. Call it after [`Device::enable`], and drop the window
    /// and every copy of it before the device's attributes are set back
    /// and before boot services end.
    ///
    /// # Errors
    ///
    /// As [`Device::memory_bar`], and `EFI_UNSUPPORTED` for a BAR that is
    /// not memory or does not fit this machine's addresses.
    pub fn registers(&self, firmware: &Firmware, bar: u8) -> Result<Mmio> {
        let (address, length) = self.memory_bar(firmware, bar)?.ok_or(Status::UNSUPPORTED)?;
        let base = usize::try_from(address).map_err(|_| Status::UNSUPPORTED)?;
        let length = usize::try_from(length).map_err(|_| Status::UNSUPPORTED)?;
        base.checked_add(length).ok_or(Status::UNSUPPORTED)?;
        // SAFETY: while boot services run, the firmware maps every address
        // one to one (UEFI 2.10, 2.3.4), and the PCI bus driver set the
        // BAR's range aside as memory-mapped I/O, which the firmware maps
        // uncached; the range is the device's registers, which nothing
        // else here treats as memory. The window lives only while the
        // caller drives the device, as this method's contract asks.
        Ok(unsafe { Mmio::new(base, length) })
    }

    /// Whether a firmware driver drives the device (has its PCI I/O
    /// protocol open `BY_DRIVER`), as a maker's driver that plays a chime
    /// at power-on may: the boot manager then leaves the device alone.
    ///
    /// # Errors
    ///
    /// The firmware's status.
    pub fn driven_by_firmware(&self, firmware: &Firmware) -> Result<bool> {
        let mut entries: *mut r_efi::system::OpenProtocolInformationEntry = ptr::null_mut();
        let mut count = 0;
        // SAFETY: OpenProtocolInformation writes a pool buffer of `count`
        // entries into `entries`, or nothing when it fails.
        let status = unsafe {
            (boot(firmware).open_protocol_information)(
                self.handle.as_raw(),
                ptr::from_ref(&pci_io::PROTOCOL_GUID).cast_mut(),
                &raw mut entries,
                &raw mut count,
            )
        };
        check(status)?;
        if entries.is_null() {
            return Ok(false);
        }
        // SAFETY: on success `entries` holds `count` entries, until freed.
        let opened = unsafe { core::slice::from_raw_parts(entries, count) };
        let driven = opened.iter().any(|entry| entry.attributes & OPEN_PROTOCOL_BY_DRIVER != 0);
        free_pool(firmware, entries.cast());
        Ok(driven)
    }

    /// The device's PCI I/O protocol, for [`crate::dma`].
    pub(crate) fn protocol(&self) -> NonNull<pci_io::Protocol> {
        self.protocol
    }
}
