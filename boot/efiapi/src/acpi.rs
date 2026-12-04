// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! ACPI's root pointer and the system table's address, from the firmware's
//! configuration table (UEFI 2.10, 4.6).
//!
//! The stub passes the kernel both root pointers the firmware lists, as
//! GRUB does (tags 14 and 15 of the boot information), and the address of
//! the system table (tag 12). The boot manager reads the root pointer to
//! find ACPI's SPCR table for a serial port.

use alloc::vec::Vec;
use core::slice;

use r_efi::base::Guid;
use r_efi::system::{ACPI_10_TABLE_GUID, ACPI_20_TABLE_GUID, ConfigurationTable};

use crate::Firmware;
use crate::firmware::{system_table, system_table_address as address_of_system_table};

/// The size of a version 1 RSDP (ACPI 6.5, 5.2.5.3).
const RSDP_V1_SIZE: usize = 20;

/// The size of a version 2 RSDP up to its extended checksum.
const RSDP_V2_SIZE: usize = 36;

/// The most bytes a version 2 RSDP's `Length` may say; the real one is 36.
const RSDP_V2_MAX_SIZE: usize = 4096;

/// A root system description pointer, copied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rsdp {
    /// Where the firmware keeps it.
    pub address: u64,
    /// Its bytes: 20 for a version 1 pointer, its `Length` for version 2.
    pub bytes: Vec<u8>,
}

/// The root pointer: the ACPI 2.0 one when the firmware lists it, else the
/// ACPI 1.0 one.
pub fn rsdp(firmware: &Firmware) -> Option<Rsdp> {
    rsdp_v2(firmware).or_else(|| rsdp_v1(firmware))
}

/// The ACPI 1.0 root pointer, 20 bytes.
pub fn rsdp_v1(firmware: &Firmware) -> Option<Rsdp> {
    let table = find(firmware, &ACPI_10_TABLE_GUID)?;
    Some(Rsdp { address: table.addr() as u64, bytes: copy(table, RSDP_V1_SIZE) })
}

/// The ACPI 2.0 root pointer, of the length its own field gives. A pointer
/// that says it is version 1, or one whose length is not 36 to 4096 bytes,
/// is not taken for one.
pub fn rsdp_v2(firmware: &Firmware) -> Option<Rsdp> {
    let table = find(firmware, &ACPI_20_TABLE_GUID)?;
    let header = copy(table, RSDP_V2_SIZE);
    let revision = header[15];
    let length =
        usize::try_from(u32::from_le_bytes([header[20], header[21], header[22], header[23]]))
            .ok()?;
    if revision < 2 || !(RSDP_V2_SIZE..=RSDP_V2_MAX_SIZE).contains(&length) {
        return None;
    }
    Some(Rsdp { address: table.addr() as u64, bytes: copy(table, length) })
}

/// The address of the firmware's system table, which the kernel is told.
pub fn system_table_address(_: &Firmware) -> u64 {
    address_of_system_table() as u64
}

/// The table the firmware lists under `guid`.
fn find(firmware: &Firmware, guid: &Guid) -> Option<*const u8> {
    let table = system_table(firmware);
    // SAFETY: the system table's `number_of_table_entries` entries start at
    // `configuration_table`, and stay while boot services run.
    let entries: &[ConfigurationTable] =
        unsafe { slice::from_raw_parts(table.configuration_table, table.number_of_table_entries) };
    // A firmware that lists the table with no address has none to give.
    entries
        .iter()
        .find(|entry| entry.vendor_guid == *guid)
        .map(|entry| entry.vendor_table.cast_const().cast())
        .filter(|table: &*const u8| !table.is_null())
}

/// A copy of the `length` bytes at `table`, which is not null.
fn copy(table: *const u8, length: usize) -> Vec<u8> {
    // SAFETY: `find` gives only addresses that are not null, the firmware's
    // ACPI tables are readable memory, and the sizes asked for are those of
    // the root pointer's own definition.
    unsafe { slice::from_raw_parts(table, length) }.to_vec()
}
