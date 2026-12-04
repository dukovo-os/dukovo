// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Multiboot2 boot information the stub hands the kernel (ADR 0961).
//!
//! The stub builds what GRUB 2.12 passes on `x86_64-efi`, tag by tag, so that
//! the kernel's parser (`radix_bootinfo`, `kernel/lib/bootinfo`) sees no
//! difference, and adds one tag of Dukovo's own. The tags are written in this
//! order, each at an 8-byte boundary: 1 command line, 2 boot loader name, 3
//! one for each module, 6 memory map, 8 framebuffer (if the firmware has one),
//! 12 EFI 64-bit system table, 14 and 15 the ACPI RSDPs (as many as the
//! firmware has), 17 EFI memory map, `0x4b55_4400` what the stub found of
//! Secure Boot ([`SecureBoot`], ADR 0968), and 0 to end.
//!
//! Boot services end before the memory map is final, and nothing may be
//! allocated after, so the stub allocates the buffer from [`size`], with room
//! for more descriptors than the map has, and fills it with [`write`] from the
//! final map. Tag 6 converts each EFI descriptor's type as GRUB 2.12's
//! `grub_efi_mmap_iterate` does ([`basic_type`]); tag 17 holds the
//! descriptors as the firmware gave them.
//!
//! Tag 6 is also merged as GRUB's `grub_mmap_iterate` merges it: in address
//! order, with descriptors that touch and have the same tag-6 type made one
//! entry. The kernel keeps only the first 128 entries it is given
//! (`set_memory_map` in `kernel/arch/x86_64/src/memory.rs`) and merges after
//! that cut, while a firmware's map often has more descriptors than that
//! with long runs of boot services' and the loader's memory side by side, so
//! a map passed one entry for each descriptor could lose its highest memory
//! where GRUB's would not. Tag 17 is not merged, as GRUB's is not.
//!
//! If the kernel says the boot information is wrong, the tests
//! `mb2_read_back_by_the_kernel` and `mb2_basic_types` are where to look: they
//! read what [`write`] makes with the kernel's own parser.

use core::fmt;

use crate::framebuffer::Framebuffer;
use crate::le::{u32_field, u64_field};
use crate::memory::{
    EFI_ACPI_MEMORY_NVS, EFI_ACPI_RECLAIM_MEMORY, EFI_BOOT_SERVICES_CODE, EFI_BOOT_SERVICES_DATA,
    EFI_CONVENTIONAL_MEMORY, EFI_LOADER_CODE, EFI_LOADER_DATA, EFI_PERSISTENT_MEMORY,
    EFI_RUNTIME_SERVICES_CODE, EFI_UNUSABLE_MEMORY,
};

/// A tag-6 type: memory the kernel may use.
pub const MEMORY_AVAILABLE: u32 = 1;
/// A tag-6 type: memory that is kept from every system.
pub const MEMORY_RESERVED: u32 = 2;
/// A tag-6 type: ACPI tables, usable once read.
pub const MEMORY_ACPI_RECLAIMABLE: u32 = 3;
/// A tag-6 type: memory the firmware keeps across sleep.
pub const MEMORY_ACPI_NVS: u32 = 4;
/// A tag-6 type: memory in which errors were detected.
pub const MEMORY_DEFECTIVE: u32 = 5;
/// A tag-6 type GRUB gives memory that keeps its contents (E820 type 7).
pub const MEMORY_PERSISTENT: u32 = 7;
/// A tag-6 type GRUB gives the firmware's runtime code (its `GRUB_MEMORY_CODE`).
pub const MEMORY_FIRMWARE_CODE: u32 = 20;

const TAG_END: u32 = 0;
const TAG_COMMAND_LINE: u32 = 1;
const TAG_BOOT_LOADER_NAME: u32 = 2;
const TAG_MODULE: u32 = 3;
const TAG_MEMORY_MAP: u32 = 6;
const TAG_FRAMEBUFFER: u32 = 8;
const TAG_EFI64_SYSTEM_TABLE: u32 = 12;
const TAG_ACPI_OLD_RSDP: u32 = 14;
const TAG_ACPI_NEW_RSDP: u32 = 15;
const TAG_EFI_MEMORY_MAP: u32 = 17;
/// Dukovo's own: `DUK` and a zero byte, far from Multiboot2's numbers.
const TAG_DUKOVO: u32 = 0x4b55_4400;

/// The bits of the Dukovo tag's flags word, as `radix_bootinfo::secure_boot`
/// reads them.
const SECURE_BOOT_ON: u32 = 1 << 0;
const SECURE_BOOT_SETUP_MODE: u32 = 1 << 1;
const SECURE_BOOT_DEPLOYED_MODE: u32 = 1 << 2;
const SECURE_BOOT_READ_FAILED: u32 = 1 << 3;

/// The framebuffer tag's type for direct RGB color.
const FRAMEBUFFER_RGB: u8 = 1;
/// Bits in a pixel of every framebuffer the stub names.
const FRAMEBUFFER_BITS_PER_PIXEL: u8 = 32;

/// Bytes of the boot information's fixed header: its size and a reserved word.
const HEADER_SIZE: usize = 8;
/// Bytes of every tag's header: its type and its size.
const TAG_HEADER_SIZE: usize = 8;
/// Bytes of a tag-6 entry: address, length, type and a reserved word.
const MEMORY_ENTRY_SIZE: usize = 24;
/// Bytes of the framebuffer tag for an RGB screen, before padding.
const FRAMEBUFFER_TAG_SIZE: usize = 38;
/// Bytes of the Dukovo tag: its header, the flags and a reserved word.
const DUKOVO_TAG_SIZE: usize = TAG_HEADER_SIZE + 8;
/// Bytes of an ACPI 1.0 RSDP.
const RSDP_V1_SIZE: usize = 20;
/// Bytes of an `EFI_MEMORY_DESCRIPTOR` through its last field (UEFI 2.10,
/// section 7.2): the least a descriptor holds, as the kernel's parser needs.
const MIN_DESCRIPTOR_SIZE: usize = 40;

/// A module the kernel loads with the stub, found by `word` on its Multiboot2
/// command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Module<'a> {
    /// Physical address of the first byte.
    pub start: u32,
    /// Physical address after the last byte.
    pub end: u32,
    /// What the kernel finds the module by.
    pub word: &'a str,
}

/// The firmware's memory map as it gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EfiMap<'a> {
    /// Bytes from one descriptor to the next, at least 40.
    pub descriptor_size: u32,
    /// The descriptors' version, 1.
    pub version: u32,
    /// The descriptors, one after another.
    pub bytes: &'a [u8],
}

/// What the stub read of the firmware's Secure Boot variables before boot
/// services ended. The kernel locks down by it (ADR 0968): it comes from code
/// the firmware checked, in memory no disk reaches, so no file or flag can
/// make it say off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SecureBoot {
    /// `SecureBoot` is 1: the firmware checks what it starts.
    pub on: bool,
    /// `SetupMode` is 1: no platform key is enrolled.
    pub setup_mode: bool,
    /// `DeployedMode` is 1.
    pub deployed_mode: bool,
    /// `SecureBoot` could not be read, which the kernel takes as on.
    pub read_failed: bool,
}

impl SecureBoot {
    /// The tag's flags word.
    fn flags(self) -> u32 {
        let bit = |set: bool, bit: u32| if set { bit } else { 0 };
        bit(self.on, SECURE_BOOT_ON)
            | bit(self.setup_mode, SECURE_BOOT_SETUP_MODE)
            | bit(self.deployed_mode, SECURE_BOOT_DEPLOYED_MODE)
            | bit(self.read_failed, SECURE_BOOT_READ_FAILED)
    }
}

/// Everything the boot information holds.
#[derive(Clone, Copy, Debug)]
pub struct Parts<'a> {
    /// The kernel's command line.
    pub command_line: &'a str,
    /// The boot loader's name, as `Dukovo boot manager <version>`.
    pub loader_name: &'a str,
    /// The modules, in the order they are loaded.
    pub modules: &'a [Module<'a>],
    /// The screen, if the firmware has a framebuffer.
    pub framebuffer: Option<Framebuffer>,
    /// The ACPI 1.0 RSDP, copied from the firmware's tables.
    pub rsdp_v1: Option<[u8; 20]>,
    /// The ACPI 2.0 RSDP: 36 bytes, or what its length field says.
    pub rsdp_v2: Option<&'a [u8]>,
    /// Physical address of the EFI system table.
    pub system_table: u64,
    /// The memory map, from which tags 6 and 17 are made.
    pub efi_map: EfiMap<'a>,
    /// What the stub found of Secure Boot, for the Dukovo tag.
    pub secure_boot: SecureBoot,
}

/// Why the boot information could not be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mb2Error {
    /// The buffer is smaller than [`size`] says the information needs.
    TooSmall,
    /// The memory map's descriptors are smaller than 40 bytes.
    BadEfiMap,
    /// The information would be larger than 4 GiB, which its size field
    /// cannot say.
    TooLarge,
}

impl fmt::Display for Mb2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Mb2Error::TooSmall => "the buffer for the boot information is too small",
            Mb2Error::BadEfiMap => {
                "the firmware's memory map has descriptors smaller than 40 bytes"
            }
            Mb2Error::TooLarge => "the boot information would be larger than 4 GiB",
        })
    }
}

impl core::error::Error for Mb2Error {}

/// The tag-6 type of memory the EFI type `efi_type` describes, as GRUB 2.12
/// gives it (`grub_efi_mmap_iterate` in `grub-core/mmap/efi/mmap.c`, with boot
/// services' memory not kept apart, as `grub_machine_mmap_iterate` calls it).
///
/// Boot services' code and data, the loader's and free memory are available:
/// the stub's own buffers are `EfiLoaderData`, which the kernel reserves by
/// address, as it does GRUB's. A type the table does not know is reserved,
/// as GRUB treats it.
pub fn basic_type(efi_type: u32) -> u32 {
    match efi_type {
        EFI_LOADER_CODE
        | EFI_LOADER_DATA
        | EFI_BOOT_SERVICES_CODE
        | EFI_BOOT_SERVICES_DATA
        | EFI_CONVENTIONAL_MEMORY => MEMORY_AVAILABLE,
        EFI_RUNTIME_SERVICES_CODE => MEMORY_FIRMWARE_CODE,
        EFI_UNUSABLE_MEMORY => MEMORY_DEFECTIVE,
        EFI_ACPI_RECLAIM_MEMORY => MEMORY_ACPI_RECLAIMABLE,
        EFI_ACPI_MEMORY_NVS => MEMORY_ACPI_NVS,
        EFI_PERSISTENT_MEMORY => MEMORY_PERSISTENT,
        // Reserved, runtime data, memory-mapped I/O and its ports, PAL code,
        // unaccepted memory, and the types of firmware newer than this table.
        _ => MEMORY_RESERVED,
    }
}

/// `bytes` rounded up to the 8-byte boundary every tag starts on.
fn padded(bytes: usize) -> usize {
    bytes.saturating_add(7) & !7
}

/// Size of a tag whose body is a NUL-terminated string.
fn string_tag_size(text: &str) -> usize {
    TAG_HEADER_SIZE + text.len() + 1
}

fn module_tag_size(module: &Module<'_>) -> usize {
    TAG_HEADER_SIZE + 8 + module.word.len() + 1
}

fn memory_map_tag_size(entries: usize) -> usize {
    TAG_HEADER_SIZE + 8 + entries.saturating_mul(MEMORY_ENTRY_SIZE)
}

/// The most bytes the boot information takes when the memory map is
/// `map_bytes` long, for `parts`' other fields and its descriptor size: the
/// size if no two descriptors merge in tag 6. The map's own bytes in `parts`
/// are not read, so the stub can size the buffer from the map it has, plus
/// room for the descriptors boot services' end may add.
pub fn size(parts: &Parts<'_>, map_bytes: usize) -> usize {
    // A descriptor size of 0 makes no entries; `write` refuses such a map.
    let entries = map_bytes.checked_div(parts.efi_map.descriptor_size as usize).unwrap_or(0);
    let mut total = HEADER_SIZE;
    let mut add = |tag_size: usize| total = total.saturating_add(padded(tag_size));
    add(string_tag_size(parts.command_line));
    add(string_tag_size(parts.loader_name));
    for module in parts.modules {
        add(module_tag_size(module));
    }
    add(memory_map_tag_size(entries));
    if parts.framebuffer.is_some() {
        add(FRAMEBUFFER_TAG_SIZE);
    }
    add(TAG_HEADER_SIZE + 8);
    if parts.rsdp_v1.is_some() {
        add(TAG_HEADER_SIZE + RSDP_V1_SIZE);
    }
    if let Some(rsdp) = parts.rsdp_v2 {
        add(TAG_HEADER_SIZE.saturating_add(rsdp.len()));
    }
    add(TAG_HEADER_SIZE.saturating_add(8).saturating_add(map_bytes));
    add(DUKOVO_TAG_SIZE);
    add(TAG_HEADER_SIZE);
    total
}

/// Writes the boot information for `parts` at the start of `out` and returns
/// its length, which is what its size field says. Padding is zero. The
/// buffer must be [`size`] bytes for the map in `parts` or more; nothing is
/// allocated. The length is less than [`size`] where descriptors merge in
/// tag 6, and the bytes from the length to `size` are zero. Bytes of `out`
/// after those are not touched.
///
/// # Errors
///
/// [`Mb2Error`] when `out` is too small, the descriptors are smaller than 40
/// bytes, or the information would not fit a 32-bit size.
pub fn write(out: &mut [u8], parts: &Parts<'_>) -> Result<usize, Mb2Error> {
    let map = &parts.efi_map;
    let descriptor_size = map.descriptor_size as usize;
    if descriptor_size < MIN_DESCRIPTOR_SIZE {
        return Err(Mb2Error::BadEfiMap);
    }
    let needed = size(parts, map.bytes.len());
    let total = u32::try_from(needed).map_err(|_| Mb2Error::TooLarge)?;
    let out = out.get_mut(..needed).ok_or(Mb2Error::TooSmall)?;
    out.fill(0);

    // Every tag fits `out`, which is exactly `needed` bytes, so each write
    // below is in range.
    let mut writer = Writer { out, at: 0 };
    // The size is that of an unmerged tag 6, until the tag is written.
    writer.u32(total);
    writer.u32(0);
    writer.string_tag(TAG_COMMAND_LINE, parts.command_line);
    writer.string_tag(TAG_BOOT_LOADER_NAME, parts.loader_name);
    for module in parts.modules {
        writer.tag(TAG_MODULE, module_tag_size(module), |w| {
            w.u32(module.start);
            w.u32(module.end);
            w.string(module.word);
        });
    }
    writer.memory_map(map.bytes, descriptor_size);
    if let Some(framebuffer) = &parts.framebuffer {
        writer.framebuffer(framebuffer);
    }
    writer.tag(TAG_EFI64_SYSTEM_TABLE, TAG_HEADER_SIZE + 8, |w| w.u64(parts.system_table));
    if let Some(rsdp) = &parts.rsdp_v1 {
        writer.tag(TAG_ACPI_OLD_RSDP, TAG_HEADER_SIZE + RSDP_V1_SIZE, |w| w.bytes(rsdp));
    }
    if let Some(rsdp) = parts.rsdp_v2 {
        writer.tag(TAG_ACPI_NEW_RSDP, TAG_HEADER_SIZE + rsdp.len(), |w| w.bytes(rsdp));
    }
    writer.tag(TAG_EFI_MEMORY_MAP, TAG_HEADER_SIZE + 8 + map.bytes.len(), |w| {
        w.u32(map.descriptor_size);
        w.u32(map.version);
        w.bytes(map.bytes);
    });
    writer.tag(TAG_DUKOVO, DUKOVO_TAG_SIZE, |w| {
        w.u32(parts.secure_boot.flags());
        w.u32(0);
    });
    writer.tag(TAG_END, TAG_HEADER_SIZE, |_| {});
    let length = writer.at;
    // `length` is at most `needed`, which fits 32 bits.
    writer.out[..4].copy_from_slice(&(length as u32).to_le_bytes());
    Ok(length)
}

/// Merges each entry of `entries`, which are by ascending address, into the
/// one before it if that ends where it starts and has its type, and returns
/// how many entries are left, at the front. Entries that overlap are left
/// apart: the kernel merges those itself.
fn merge_touching(entries: &mut [[u8; MEMORY_ENTRY_SIZE]]) -> usize {
    let mut kept = 0usize;
    for index in 0..entries.len() {
        let entry = entries[index];
        if let Some(last) = kept.checked_sub(1).map(|last| &mut entries[last]) {
            let (start, length) = (u64_field(last, 0), u64_field(last, 8));
            if start.checked_add(length) == Some(u64_field(&entry, 0))
                && u32_field(last, 16) == u32_field(&entry, 16)
            {
                let merged = length.saturating_add(u64_field(&entry, 8));
                last[8..16].copy_from_slice(&merged.to_le_bytes());
                continue;
            }
        }
        entries[kept] = entry;
        kept += 1;
    }
    kept
}

/// Writes little-endian fields one after another into a buffer.
struct Writer<'a> {
    out: &'a mut [u8],
    at: usize,
}

impl Writer<'_> {
    fn bytes(&mut self, bytes: &[u8]) {
        self.out[self.at..self.at + bytes.len()].copy_from_slice(bytes);
        self.at += bytes.len();
    }

    fn u8(&mut self, value: u8) {
        self.bytes(&[value]);
    }

    fn u32(&mut self, value: u32) {
        self.bytes(&value.to_le_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.bytes(&value.to_le_bytes());
    }

    /// `text` and the NUL that ends it.
    fn string(&mut self, text: &str) {
        self.bytes(text.as_bytes());
        self.u8(0);
    }

    /// A tag of `kind` whose size field is `size`, and whose body `body`
    /// writes; the next tag starts at the next 8-byte boundary.
    fn tag(&mut self, kind: u32, size: usize, body: impl FnOnce(&mut Self)) {
        let start = self.at;
        self.u32(kind);
        // `write` checked that the whole information fits 32 bits.
        self.u32(size as u32);
        body(self);
        self.at = start + padded(size);
    }

    fn string_tag(&mut self, kind: u32, text: &str) {
        self.tag(kind, string_tag_size(text), |w| w.string(text));
    }

    /// Tag 6: the descriptors of `map` as entries with the type converted,
    /// sorted by address, with touching entries of one type merged.
    ///
    /// The entries are written where the tag's unmerged entries would go,
    /// sorted and merged there, and the tag ends where the last entry does.
    /// What the merge frees is zeroed, so that the tags after it are written
    /// over zeros, as every tag is.
    fn memory_map(&mut self, map: &[u8], descriptor_size: usize) {
        let start = self.at;
        self.u32(TAG_MEMORY_MAP);
        // The size, once the entries are merged.
        self.u32(0);
        self.u32(MEMORY_ENTRY_SIZE as u32);
        self.u32(0);
        let entries_at = self.at;
        for descriptor in map.chunks_exact(descriptor_size) {
            let pages = u64_field(descriptor, 24);
            // A descriptor of no memory is no entry, and does not keep its
            // neighbors apart.
            if pages == 0 {
                continue;
            }
            self.u64(u64_field(descriptor, 8));
            self.u64(pages.saturating_mul(4096));
            self.u32(basic_type(u32_field(descriptor, 0)));
            self.u32(0);
        }
        let written_to = self.at;
        let (entries, _) = self.out[entries_at..written_to].as_chunks_mut::<MEMORY_ENTRY_SIZE>();
        entries.sort_unstable_by_key(|entry| {
            (u64_field(entry, 0), u64_field(entry, 8), u32_field(entry, 16))
        });
        let kept = merge_touching(entries);
        let end = entries_at + kept * MEMORY_ENTRY_SIZE;
        self.out[end..written_to].fill(0);
        let size = end - start;
        self.out[start + 4..start + 8].copy_from_slice(&(size as u32).to_le_bytes());
        self.at = start + padded(size);
    }

    fn framebuffer(&mut self, framebuffer: &Framebuffer) {
        self.tag(TAG_FRAMEBUFFER, FRAMEBUFFER_TAG_SIZE, |w| {
            w.u64(framebuffer.address);
            w.u32(framebuffer.pitch);
            w.u32(framebuffer.width);
            w.u32(framebuffer.height);
            w.u8(FRAMEBUFFER_BITS_PER_PIXEL);
            w.u8(FRAMEBUFFER_RGB);
            w.bytes(&[0, 0]);
            for field in [framebuffer.rgb.red, framebuffer.rgb.green, framebuffer.rgb.blue] {
                w.u8(field.position);
                w.u8(field.size);
            }
        });
    }
}

#[cfg(test)]
mod tests;
