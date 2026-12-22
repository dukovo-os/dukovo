// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/kernel/firmware/acpi/tables`: the firmware's ACPI tables as it gave
//! them, a file each, as Linux's `/sys/firmware/acpi/tables` has them:
//! every table the XSDT lists (the RSDT, on a machine whose RSDP names no
//! XSDT), and the DSDT and the FACS the first FADT points to. A file is
//! named by its table's signature (`APIC`, `DSDT`, `FACP`); a signature
//! that more than one table has numbers each of them from 1 (`SSDT1`,
//! `SSDT2`).
//!
//! A file holds the table's bytes unchanged, its header and a checksum
//! that does not add up included, read from the firmware's memory each time
//! it is read: nothing of a table is copied when the kernel starts.
//! Only root may read them, as a table holds addresses of the firmware's
//! memory. The list is made when the tree is, from the headers: a
//! table is left out if its address and length are not all in memory the
//! firmware's map lists, as a table there may be device registers, or if
//! its signature is not four printable characters. A line in the log
//! says how many.

use alloc::vec::Vec;
use core::any::Any;
use core::fmt::Write;

use radix_acpi::Rsdp;
use radix_hal::{Aml, MemoryKind};
use radix_hw::Mmio;
use radix_klog::{TextBuf, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_vfs::synthetic::{FixedDir, ListedDir, Listing};
use radix_vfs::{Access, Error, Kind, Node, NodeRef, Out, Result, Stat, mem, next_id};

use super::memory_map;
use crate::Arch;

/// Bytes in the header every table but the FACS starts with.
const HEADER: usize = 36;

/// Bytes the FACS has to have for its signature and length to be read.
const FACS_LEAST: u32 = 8;

/// The most entries read from the XSDT or RSDT. Firmware lists a few dozen.
const MAX_ENTRIES: usize = 256;

/// The longest table that is shown: a real one is a few hundred KiB at
/// most, and a length far beyond that is a table that is not one.
const MAX_LENGTH: u32 = 32 << 20;

/// How many bytes of a table a read copies at once.
const CHUNK: usize = 256;

/// Where the FADT names the FACS and the DSDT: the 32-bit fields, and the
/// 64-bit ones of ACPI 2.0 and later.
const FIRMWARE_CTRL: usize = 36;
const DSDT: usize = 40;
const X_FIRMWARE_CTRL: usize = 132;
const X_DSDT: usize = 140;

/// How much of the FADT holds those fields.
const FADT_FIELDS: usize = X_DSDT + 8;

/// A table the firmware lists.
struct Table {
    signature: [u8; 4],
    /// Which of the tables with its signature it is, counting from 1, or
    /// 0 for the only one.
    number: u16,
    address: u64,
    length: u32,
}

impl Table {
    /// The name of its file.
    fn name(&self) -> TextBuf<12> {
        let mut name = TextBuf::new();
        if let Ok(signature) = core::str::from_utf8(&self.signature) {
            name.push_str(signature);
        }
        if self.number > 0 {
            let _ = write!(name, "{}", self.number);
        }
        name
    }
}

/// Adds `acpi` to `firmware`, when the firmware has tables.
pub(super) fn add(firmware: &FixedDir) -> Result<()> {
    let Some(tables) = find()? else { return Ok(()) };
    let tables: radix_vfs::mem::KBox<dyn Listing> = mem::boxed(Tables(tables))?;
    firmware.add_dir("acpi", next_id())?.add("tables", ListedDir::make(next_id(), tables)?)
}

/// Firmware memory mapped to read, until it is dropped.
struct Mapped {
    window: Mmio,
    virt: usize,
    len: usize,
}

impl Mapped {
    /// Maps `len` bytes from `address`; `None` if there is no room to.
    #[allow(unsafe_code)]
    fn new(address: u64, len: usize) -> Option<Mapped> {
        let virt = Arch::map_firmware(address, len)?;
        // SAFETY: `map_firmware` mapped `address..address + len` readable
        // at `virt`, and it stays mapped until `drop` below undoes that;
        // the window is the only copy of it, never written, and read
        // only a byte at a time, so that neither its alignment nor an
        // access to it that the firmware's device memory does not allow
        // matters.
        let window = unsafe { Mmio::new(virt, len) };
        Some(Mapped { window, virt, len })
    }

    /// Fills `out` from `offset` into the mapping; `None` if that is
    /// not all inside it.
    fn read(&self, offset: usize, out: &mut [u8]) -> Option<()> {
        if offset.checked_add(out.len())? > self.len {
            return None;
        }
        for (at, byte) in out.iter_mut().enumerate() {
            *byte = self.window.read8(offset + at);
        }
        Some(())
    }

    /// The 32-bit number at `offset`.
    fn u32(&self, offset: usize) -> Option<u32> {
        let mut bytes = [0; 4];
        self.read(offset, &mut bytes)?;
        Some(u32::from_le_bytes(bytes))
    }

    /// The 64-bit number at `offset`.
    fn u64(&self, offset: usize) -> Option<u64> {
        let mut bytes = [0; 8];
        self.read(offset, &mut bytes)?;
        Some(u64::from_le_bytes(bytes))
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        Arch::unmap_firmware(self.virt, self.len);
    }
}

/// Whether all of the `len` bytes from `address` are in memory the
/// firmware's map lists, as anything but faulty: an address in none of
/// its ranges may be a device's registers, which reading can disturb.
fn listed(address: u64, len: u64) -> bool {
    let Some(end) = address.checked_add(len) else { return false };
    let mut at = address;
    // A range that crosses from one region into the next is listed whole.
    while at < end {
        let region = memory_map()
            .iter()
            .find(|r| r.kind != MemoryKind::Defective && (r.start..r.end).contains(&at));
        let Some(region) = region else { return false };
        at = region.end;
    }
    true
}

/// The signature and length in the header of the table at `address`, if
/// the table is all in listed memory and long enough to be one. A FACS
/// has no header, only a signature and a length.
fn header(address: u64) -> Option<([u8; 4], u32)> {
    if !listed(address, 8) {
        return None;
    }
    let map = Mapped::new(address, 8)?;
    let mut signature = [0; 4];
    map.read(0, &mut signature)?;
    let length = map.u32(4)?;
    let least = if &signature == b"FACS" { FACS_LEAST } else { HEADER as u32 };
    (length >= least && length <= MAX_LENGTH && listed(address, u64::from(length)))
        .then_some((signature, length))
}

/// Whether `signature` can name a file.
fn nameable(signature: [u8; 4]) -> bool {
    signature.iter().all(|&byte| byte.is_ascii_graphic() && byte != b'/')
}

/// The tables the firmware lists, `None` on a machine without any; an
/// error if there is no memory to hold them.
#[inline(never)]
fn find() -> Result<Option<Vec<Table, Kmalloc>>> {
    let Some(root) = root() else { return Ok(None) };
    let mut tables = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    let (mut skipped, mut fadt) = (0, None);
    for address in root {
        let Some((signature, length)) = push(&mut tables, address, None)? else {
            skipped += 1;
            continue;
        };
        if &signature == b"FACP" && fadt.is_none() {
            fadt = Some((address, length));
        }
    }
    if let Some((address, length)) = fadt {
        let (dsdt, facs) = pointed_to(address, length);
        for (address, signature) in [(dsdt, b"DSDT"), (facs, b"FACS")] {
            // A firmware may list them as well.
            if address != 0
                && !tables.iter().any(|table| table.address == address)
                && push(&mut tables, address, Some(signature))?.is_none()
            {
                skipped += 1;
            }
        }
    }
    if skipped > 0 {
        warn!("ACPI: {skipped} of the firmware's tables are not in /kernel/firmware/acpi/tables");
    }
    number_duplicates(&mut tables);
    Ok(Some(tables))
}

/// The addresses of the tables the XSDT, or the RSDT if the RSDP names no
/// XSDT, lists.
fn root() -> Option<Vec<u64, Kmalloc>> {
    let address = Arch::acpi_rsdp()?;
    let mut bytes = [0; Rsdp::V2_LEN];
    Mapped::new(address, bytes.len())?.read(0, &mut bytes)?;
    let rsdp = Rsdp::parse(&bytes).ok()?;
    let (root, size, signature) = if rsdp.revision >= 2 && rsdp.xsdt_address != 0 {
        (rsdp.xsdt_address, 8, b"XSDT")
    } else {
        (u64::from(rsdp.rsdt_address), 4, b"RSDT")
    };
    let (found, length) = header(root)?;
    if &found != signature {
        return None;
    }
    let count = ((length as usize).saturating_sub(HEADER) / size).min(MAX_ENTRIES);
    let map = Mapped::new(root, HEADER + count * size)?;
    let mut entries = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    entries.try_reserve(count).ok()?;
    for index in 0..count {
        let mut entry = [0; 8];
        map.read(HEADER + index * size, &mut entry[..size])?;
        let _ = entries.push_within_capacity(u64::from_le_bytes(entry));
    }
    Some(entries)
}

/// The addresses of the DSDT and the FACS that the FADT at `address`, of
/// `length` bytes, points to: its 64-bit fields if it has them and they
/// say something, else its 32-bit ones. 0 for one it does not name.
fn pointed_to(address: u64, length: u32) -> (u64, u64) {
    let length = (length as usize).min(FADT_FIELDS);
    let Some(map) = Mapped::new(address, length) else { return (0, 0) };
    let pick = |wide: usize, narrow: usize| {
        map.u64(wide).filter(|&at| at != 0).or_else(|| map.u32(narrow).map(u64::from)).unwrap_or(0)
    };
    (pick(X_DSDT, DSDT), pick(X_FIRMWARE_CTRL, FIRMWARE_CTRL))
}

/// Adds the table at `address` to `tables`, if it has the `expected`
/// signature (any, if none is said) and can be shown: gives its signature
/// and length, or `None` if it is left out.
fn push(
    tables: &mut Vec<Table, Kmalloc>,
    address: u64,
    expected: Option<&[u8; 4]>,
) -> Result<Option<([u8; 4], u32)>> {
    let Some((signature, length)) = header(address) else { return Ok(None) };
    if !nameable(signature) || expected.is_some_and(|expected| *expected != signature) {
        return Ok(None);
    }
    tables.try_reserve(1).map_err(|_| Error::NoMemory)?;
    let _ = tables.push_within_capacity(Table { signature, number: 0, address, length });
    Ok(Some((signature, length)))
}

/// Numbers the tables that share a signature, each from 1.
fn number_duplicates(tables: &mut [Table]) {
    for index in 0..tables.len() {
        let signature = tables[index].signature;
        let same = |table: &&Table| table.signature == signature;
        let up_to_it = tables[..=index].iter().filter(same).count();
        let all = tables.iter().filter(same).count();
        if all > 1 {
            tables[index].number = u16::try_from(up_to_it).unwrap_or(u16::MAX);
        }
    }
}

/// `tables`: a file for each table.
struct Tables(Vec<Table, Kmalloc>);

impl Listing for Tables {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        for table in &self.0 {
            if !f(table.name().as_str(), Kind::File) {
                return;
            }
        }
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let table = self.0.iter().find(|table| table.name().as_str() == name);
        let table = table.ok_or(Error::NotFound)?;
        let file = TableFile { id: next_id(), address: table.address, length: table.length };
        Ok(mem::arc(file)?)
    }
}

/// One table's file.
struct TableFile {
    id: u64,
    address: u64,
    length: u32,
}

impl Node for TableFile {
    fn access(&self) -> Access {
        Access { owner: 0, group: 0, mode: 0o400 }
    }

    fn read_only(&self) -> bool {
        true
    }

    fn stat(&self) -> Stat {
        Stat {
            kind: Kind::File,
            size: u64::from(self.length),
            allocated: 0,
            id: self.id,
            created: 0,
            modified: 0,
            accessed: 0,
            changed: 0,
            links: 1,
            device: 0,
        }
    }

    fn read(&self, offset: u64, out: &mut dyn Out) -> Result<usize> {
        let Some(left) = u64::from(self.length).checked_sub(offset).filter(|&left| left > 0) else {
            return Ok(0);
        };
        let want = usize::try_from(left).unwrap_or(usize::MAX).min(out.len());
        let mut chunk = [0; CHUNK];
        let mut done = 0;
        while done < want {
            let n = (want - done).min(CHUNK);
            let at = self.address + offset + done as u64;
            // Mapped for each chunk: a table in memory that is not RAM is
            // mapped only while it is read.
            let map = Mapped::new(at, n).ok_or(Error::NoMemory)?;
            map.read(0, &mut chunk[..n]).ok_or(Error::Io)?;
            drop(map);
            out.put(done, &chunk[..n])?;
            done += n;
        }
        Ok(done)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
