// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Safe parser for the Multiboot2 boot information structure.
//!
//! The kernel turns the address it receives from the boot loader into a byte
//! slice once; everything after that happens here, in safe code that also
//! compiles and is unit-tested on the build host.
//!
//! Reference: the Multiboot2 specification, section 3.6 "Boot information".

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use core::fmt;

/// Value a Multiboot2 boot loader leaves in EAX when it enters the kernel.
pub const MULTIBOOT2_MAGIC: u32 = 0x36d7_6289;

/// Tag type numbers this crate understands.
pub mod tag_type {
    /// Marks the end of the tag list.
    pub const END: u32 = 0;
    /// Kernel command line (NUL-terminated UTF-8).
    pub const COMMAND_LINE: u32 = 1;
    /// Boot loader name (NUL-terminated UTF-8).
    pub const BOOT_LOADER_NAME: u32 = 2;
    /// A module the boot loader loaded next to the kernel.
    pub const MODULE: u32 = 3;
    /// Memory map provided by the firmware through the boot loader.
    pub const MEMORY_MAP: u32 = 6;
    /// The framebuffer the boot loader set up.
    pub const FRAMEBUFFER: u32 = 8;
    /// EFI 32-bit system table pointer.
    pub const EFI32_SYSTEM_TABLE: u32 = 11;
    /// EFI 64-bit system table pointer.
    pub const EFI64_SYSTEM_TABLE: u32 = 12;
    /// Copy of an ACPI 1.0 RSDP.
    pub const ACPI_OLD_RSDP: u32 = 14;
    /// Copy of an ACPI 2.0 or later RSDP.
    pub const ACPI_NEW_RSDP: u32 = 15;
    /// EFI memory map.
    pub const EFI_MEMORY_MAP: u32 = 17;
    /// Dukovo's own, from its startup stub: what the stub found of Secure
    /// Boot ([`super::SecureBoot`], ADR 0968). Its number, `DUK` and a
    /// zero byte, is far from any Multiboot2 gives; GRUB writes none.
    pub const DUKOVO: u32 = 0x4b55_4400;
}

/// The bits of the [`tag_type::DUKOVO`] tag's flags word.
pub mod secure_boot {
    /// The firmware's `SecureBoot` variable is 1: it checks what it starts.
    pub const ON: u32 = 1 << 0;
    /// `SetupMode` is 1: no platform key is enrolled.
    pub const SETUP_MODE: u32 = 1 << 1;
    /// `DeployedMode` is 1: the keys cannot be cleared from the firmware's
    /// own menus.
    pub const DEPLOYED_MODE: u32 = 1 << 2;
    /// The stub could not read `SecureBoot`, which the kernel takes as on.
    pub const READ_FAILED: u32 = 1 << 3;
}

/// Memory map entry type for RAM the kernel may use.
pub const MEMORY_AVAILABLE: u32 = 1;

/// Memory map entry type for memory that is kept from every system: the
/// firmware's own, and devices' where the map names theirs at all.
pub const MEMORY_RESERVED: u32 = 2;

/// Why the boot information could not be parsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Fewer than 8 bytes, so not even the fixed header is present.
    TooShort,
    /// The `total_size` field does not match the slice it was read from.
    SizeMismatch {
        /// Size recorded in the header.
        recorded: usize,
        /// Length of the slice handed to [`BootInfo::parse`].
        actual: usize,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooShort => write!(f, "boot information shorter than its 8-byte header"),
            Error::SizeMismatch { recorded, actual } => {
                write!(f, "boot information records {recorded} bytes but {actual} were provided")
            }
        }
    }
}

/// The firmware the machine booted through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Firmware {
    /// UEFI; the boot loader passed EFI tags.
    Uefi,
    /// Legacy BIOS; no EFI tags were passed.
    Bios,
}

impl fmt::Display for Firmware {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Firmware::Uefi => "UEFI",
            Firmware::Bios => "BIOS",
        })
    }
}

/// A validated view of the boot information structure.
#[derive(Clone, Copy, Debug)]
pub struct BootInfo<'a> {
    bytes: &'a [u8],
}

impl<'a> BootInfo<'a> {
    /// Checks the fixed header and wraps the structure.
    ///
    /// `bytes` must be exactly `total_size` bytes long, starting at the
    /// structure's first byte.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < 8 {
            return Err(Error::TooShort);
        }
        let recorded = read_u32(bytes, 0).ok_or(Error::TooShort)? as usize;
        if recorded != bytes.len() {
            return Err(Error::SizeMismatch { recorded, actual: bytes.len() });
        }
        Ok(Self { bytes })
    }

    /// Iterates over the tags, stopping at the end tag or at the first
    /// malformed tag.
    pub fn tags(&self) -> Tags<'a> {
        Tags { bytes: self.bytes, offset: 8 }
    }

    /// Returns the first tag of type `typ`.
    pub fn tag(&self, typ: u32) -> Option<Tag<'a>> {
        self.tags().find(|tag| tag.typ == typ)
    }

    /// The kernel command line, if the boot loader passed one.
    pub fn command_line(&self) -> Option<&'a str> {
        self.tag(tag_type::COMMAND_LINE).and_then(|tag| c_str(tag.data))
    }

    /// The boot loader's name, for example `GRUB 2.12`.
    pub fn boot_loader_name(&self) -> Option<&'a str> {
        self.tag(tag_type::BOOT_LOADER_NAME).and_then(|tag| c_str(tag.data))
    }

    /// UEFI if any EFI tag is present, otherwise BIOS.
    pub fn firmware(&self) -> Firmware {
        let efi = self.tags().any(|tag| {
            matches!(
                tag.typ,
                tag_type::EFI32_SYSTEM_TABLE
                    | tag_type::EFI64_SYSTEM_TABLE
                    | tag_type::EFI_MEMORY_MAP
            )
        });
        if efi { Firmware::Uefi } else { Firmware::Bios }
    }

    /// The memory map, if present and well formed.
    pub fn memory_map(&self) -> Option<MemoryMap<'a>> {
        let tag = self.tag(tag_type::MEMORY_MAP)?;
        let entry_size = read_u32(tag.data, 0)? as usize;
        if entry_size < MemoryRegion::ENCODED_SIZE {
            return None;
        }
        Some(MemoryMap { entries: tag.data.get(8..)?, entry_size })
    }

    /// The framebuffer, if the boot loader set one up.
    pub fn framebuffer(&self) -> Option<FramebufferInfo> {
        let data = self.tag(tag_type::FRAMEBUFFER)?.data;
        let kind = *data.get(21)?;
        let rgb = if kind == framebuffer_type::RGB {
            let fields = data.get(24..30)?;
            Some([(fields[0], fields[1]), (fields[2], fields[3]), (fields[4], fields[5])])
        } else {
            None
        };
        Some(FramebufferInfo {
            address: read_u64(data, 0)?,
            pitch: read_u32(data, 8)?,
            width: read_u32(data, 12)?,
            height: read_u32(data, 16)?,
            bpp: *data.get(20)?,
            kind,
            rgb,
        })
    }

    /// The copy of the ACPI RSDP the boot loader passed, preferring the
    /// ACPI 2.0 one.
    pub fn acpi_rsdp(&self) -> Option<&'a [u8]> {
        self.tag(tag_type::ACPI_NEW_RSDP)
            .or_else(|| self.tag(tag_type::ACPI_OLD_RSDP))
            .map(|t| t.data)
    }

    /// The physical address of the UEFI system table, whose configuration
    /// tables say where the firmware's SMBIOS tables are, if the boot
    /// loader passed it.
    pub fn efi64_system_table(&self) -> Option<u64> {
        read_u64(self.tag(tag_type::EFI64_SYSTEM_TABLE)?.data, 0).filter(|&address| address != 0)
    }

    /// The UEFI memory map, which says where the firmware's runtime
    /// services and their data are: the boot loader passes it when it
    /// ended the firmware's boot services itself, as GRUB does. `None`
    /// without it, or if its descriptors are of a version or size this
    /// crate does not know.
    pub fn efi_memory_map(&self) -> Option<EfiMemoryMap<'a>> {
        let data = self.tag(tag_type::EFI_MEMORY_MAP)?.data;
        let size = read_u32(data, 0)? as usize;
        let version = read_u32(data, 4)?;
        // Version 1 is the only one UEFI has defined; firmware may make
        // each descriptor longer than the fields, but never shorter.
        if version != EfiMemoryDescriptor::VERSION || size < EfiMemoryDescriptor::ENCODED_SIZE {
            return None;
        }
        Some(EfiMemoryMap { descriptors: data.get(8..)?, size })
    }

    /// What Dukovo's startup stub found of Secure Boot, from its own tag;
    /// `None` from any other boot loader, or a tag shorter than its flags.
    pub fn secure_boot(&self) -> Option<SecureBoot> {
        let flags = read_u32(self.tag(tag_type::DUKOVO)?.data, 0)?;
        Some(SecureBoot {
            on: flags & secure_boot::ON != 0,
            setup_mode: flags & secure_boot::SETUP_MODE != 0,
            deployed_mode: flags & secure_boot::DEPLOYED_MODE != 0,
            read_failed: flags & secure_boot::READ_FAILED != 0,
        })
    }

    /// The modules the boot loader loaded.
    pub fn modules(&self) -> impl Iterator<Item = Module<'a>> + 'a {
        self.tags().filter(|tag| tag.typ == tag_type::MODULE).filter_map(|tag| {
            Some(Module {
                start: read_u32(tag.data, 0)?,
                end: read_u32(tag.data, 4)?,
                command_line: c_str(tag.data.get(8..)?)?,
            })
        })
    }
}

/// Framebuffer types in the framebuffer tag.
pub mod framebuffer_type {
    /// Indexed colour with a palette.
    pub const INDEXED: u8 = 0;
    /// Direct RGB colour.
    pub const RGB: u8 = 1;
    /// EGA-style text mode: the address is the VGA text buffer.
    pub const EGA_TEXT: u8 = 2;
}

/// The framebuffer tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FramebufferInfo {
    /// Physical address of the first pixel (or character cell).
    pub address: u64,
    /// Bytes per row.
    pub pitch: u32,
    /// Width in pixels (or characters).
    pub width: u32,
    /// Height in pixels (or characters).
    pub height: u32,
    /// Bits per pixel.
    pub bpp: u8,
    /// One of [`framebuffer_type`].
    pub kind: u8,
    /// For RGB framebuffers, (position, size) in bits of red, green and
    /// blue.
    pub rgb: Option<[(u8, u8); 3]>,
}

impl FramebufferInfo {
    /// The physical memory the picture takes: `pitch * height` bytes
    /// from `address`.
    pub fn range(&self) -> core::ops::Range<u64> {
        let len = u64::from(self.pitch) * u64::from(self.height);
        self.address..self.address.saturating_add(len)
    }
}

/// What Dukovo's startup stub read of the firmware's Secure Boot
/// variables before boot services ended, from code the firmware checked
/// and in memory no disk reaches: the kernel locks down by it (ADR 0968).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SecureBoot {
    /// The firmware checks what it starts.
    pub on: bool,
    /// No platform key is enrolled, so anyone may enroll keys.
    pub setup_mode: bool,
    /// The keys cannot be cleared from the firmware's own menus.
    pub deployed_mode: bool,
    /// The stub could not read whether Secure Boot is on.
    pub read_failed: bool,
}

/// A module loaded by the boot loader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Module<'a> {
    /// Physical address of the first byte.
    pub start: u32,
    /// Physical address one past the last byte.
    pub end: u32,
    /// The rest of the module's GRUB line, such as `microcode`.
    pub command_line: &'a str,
}

/// One tag: its type number and the bytes after its 8-byte header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tag<'a> {
    /// Tag type number (see [`tag_type`]).
    pub typ: u32,
    /// Tag payload, excluding the type and size fields.
    pub data: &'a [u8],
}

/// Iterator over the tags of a [`BootInfo`].
#[derive(Clone, Debug)]
pub struct Tags<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Iterator for Tags<'a> {
    type Item = Tag<'a>;

    fn next(&mut self) -> Option<Tag<'a>> {
        let typ = read_u32(self.bytes, self.offset)?;
        let size = read_u32(self.bytes, self.offset + 4)? as usize;
        if typ == tag_type::END || size < 8 {
            return None;
        }
        let data = self.bytes.get(self.offset + 8..self.offset.checked_add(size)?)?;
        // Tags start on 8-byte boundaries.
        self.offset = self.offset.checked_add(size)?.checked_next_multiple_of(8)?;
        Some(Tag { typ, data })
    }
}

/// The Multiboot2 memory map.
#[derive(Clone, Copy, Debug)]
pub struct MemoryMap<'a> {
    entries: &'a [u8],
    entry_size: usize,
}

impl<'a> MemoryMap<'a> {
    /// Iterates over the regions in the order the firmware reported them.
    pub fn regions(&self) -> impl Iterator<Item = MemoryRegion> + 'a {
        self.entries.chunks_exact(self.entry_size).filter_map(|entry| {
            Some(MemoryRegion {
                base: read_u64(entry, 0)?,
                length: read_u64(entry, 8)?,
                kind: read_u32(entry, 16)?,
            })
        })
    }

    /// Whether any byte of `range` lies in memory the map names as other
    /// than reserved: RAM, in use or not, and ACPI's tables. A card's
    /// memory is left out of the map or reserved in it, so a framebuffer
    /// of which this is true is on no card: a firmware that draws its
    /// screen only through its own calls has none to give, and a boot
    /// loader then names whatever address the firmware left, often zero.
    pub fn names_memory_in(&self, range: &core::ops::Range<u64>) -> bool {
        self.regions().any(|region| {
            region.kind != MEMORY_RESERVED
                && region.base < range.end
                && range.start < region.base.saturating_add(region.length)
        })
    }

    /// Total bytes and number of regions of usable RAM.
    pub fn usable_summary(&self) -> (u64, usize) {
        self.regions()
            .filter(|region| region.kind == MEMORY_AVAILABLE)
            .fold((0, 0), |(bytes, count), region| (bytes.saturating_add(region.length), count + 1))
    }
}

/// One region of the memory map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryRegion {
    /// Physical start address.
    pub base: u64,
    /// Length in bytes.
    pub length: u64,
    /// Region type; [`MEMORY_AVAILABLE`] is usable RAM.
    pub kind: u32,
}

impl MemoryRegion {
    /// Bytes one entry occupies in the Multiboot2 encoding.
    pub const ENCODED_SIZE: usize = 24;
}

/// The UEFI memory map from the boot information: the firmware's own
/// descriptors, as it gave them when its boot services ended.
#[derive(Clone, Copy, Debug)]
pub struct EfiMemoryMap<'a> {
    descriptors: &'a [u8],
    size: usize,
}

impl<'a> EfiMemoryMap<'a> {
    /// Iterates over the descriptors in the order the firmware gave them.
    pub fn descriptors(&self) -> impl Iterator<Item = EfiMemoryDescriptor> + 'a {
        self.descriptors.chunks_exact(self.size).filter_map(|entry| {
            Some(EfiMemoryDescriptor {
                kind: read_u32(entry, 0)?,
                // Four bytes of padding come before the addresses.
                physical_start: read_u64(entry, 8)?,
                pages: read_u64(entry, 24)?,
                attributes: read_u64(entry, 32)?,
            })
        })
    }
}

/// One descriptor of the UEFI memory map (UEFI 2.10, section 7.2,
/// `EFI_MEMORY_DESCRIPTOR`). Its virtual address is left out: it is the
/// firmware's only after `SetVirtualAddressMap`, which nothing calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EfiMemoryDescriptor {
    /// What the memory is: one of [`efi_memory_type`].
    pub kind: u32,
    /// Physical address of the first byte, on a 4 KiB boundary.
    pub physical_start: u64,
    /// Length in 4 KiB pages, whatever the machine's page size.
    pub pages: u64,
    /// The `EFI_MEMORY_*` bits: how the memory may be cached, and
    /// [`EfiMemoryDescriptor::RUNTIME`].
    pub attributes: u64,
}

impl EfiMemoryDescriptor {
    /// The descriptor version this crate reads.
    pub const VERSION: u32 = 1;
    /// Bytes of the fields this crate reads: the least a descriptor holds.
    pub const ENCODED_SIZE: usize = 40;
    /// `EFI_MEMORY_RUNTIME`: the firmware's runtime services use this
    /// memory, so it must stay mapped for them.
    pub const RUNTIME: u64 = 1 << 63;
    /// `EFI_MEMORY_UC`: the memory may be mapped uncached.
    pub const UNCACHED: u64 = 1 << 0;
    /// `EFI_MEMORY_WB`: the memory may be mapped write-back.
    pub const WRITE_BACK: u64 = 1 << 3;

    /// Whether the runtime services use this memory.
    pub fn is_runtime(&self) -> bool {
        self.attributes & Self::RUNTIME != 0
    }

    /// The physical addresses the descriptor covers; `None` if the end
    /// would pass the top of the address space.
    pub fn range(&self) -> Option<core::ops::Range<u64>> {
        let end = self.pages.checked_mul(4096)?.checked_add(self.physical_start)?;
        Some(self.physical_start..end)
    }
}

/// The types of memory in a UEFI memory map that the kernel tells apart.
pub mod efi_memory_type {
    /// Memory the firmware keeps for itself, which the system leaves alone.
    pub const RESERVED: u32 = 0;
    /// The firmware's runtime code.
    pub const RUNTIME_SERVICES_CODE: u32 = 5;
    /// The firmware's runtime data.
    pub const RUNTIME_SERVICES_DATA: u32 = 6;
    /// RAM free for the operating system.
    pub const CONVENTIONAL: u32 = 7;
    /// ACPI's tables, which the system may take back once it has read them.
    pub const ACPI_RECLAIM: u32 = 9;
    /// ACPI's memory that the firmware keeps across sleep.
    pub const ACPI_NVS: u32 = 10;
    /// Device registers the runtime services use.
    pub const MEMORY_MAPPED_IO: u32 = 11;
    /// I/O ports the runtime services reach through memory.
    pub const MEMORY_MAPPED_IO_PORT_SPACE: u32 = 12;
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let raw = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes(raw.try_into().ok()?))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let raw = bytes.get(offset..offset.checked_add(8)?)?;
    Some(u64::from_le_bytes(raw.try_into().ok()?))
}

/// Reads a NUL-terminated UTF-8 string from the start of `bytes`.
fn c_str(bytes: &[u8]) -> Option<&str> {
    let len = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    core::str::from_utf8(&bytes[..len]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a boot information structure from (type, payload) pairs.
    fn build(tags: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut out = vec![0u8; 8];
        for (typ, payload) in tags {
            out.extend_from_slice(&typ.to_le_bytes());
            out.extend_from_slice(&((payload.len() + 8) as u32).to_le_bytes());
            out.extend_from_slice(payload);
            while !out.len().is_multiple_of(8) {
                out.push(0);
            }
        }
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&8u32.to_le_bytes());
        let total = out.len() as u32;
        out[0..4].copy_from_slice(&total.to_le_bytes());
        out
    }

    fn c_string(s: &str) -> Vec<u8> {
        let mut v = s.as_bytes().to_vec();
        v.push(0);
        v
    }

    fn memory_map(regions: &[(u64, u64, u32)]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&24u32.to_le_bytes());
        v.extend_from_slice(&0u32.to_le_bytes());
        for &(base, length, kind) in regions {
            v.extend_from_slice(&base.to_le_bytes());
            v.extend_from_slice(&length.to_le_bytes());
            v.extend_from_slice(&kind.to_le_bytes());
            v.extend_from_slice(&0u32.to_le_bytes());
        }
        v
    }

    #[test]
    fn reads_strings_and_firmware() {
        let bytes = build(&[
            (tag_type::COMMAND_LINE, c_string("qemu-exit verbose")),
            (tag_type::BOOT_LOADER_NAME, c_string("GRUB 2.12")),
            (tag_type::EFI64_SYSTEM_TABLE, vec![0; 8]),
        ]);
        let info = BootInfo::parse(&bytes).unwrap();
        assert_eq!(info.command_line(), Some("qemu-exit verbose"));
        assert_eq!(info.boot_loader_name(), Some("GRUB 2.12"));
        assert_eq!(info.firmware(), Firmware::Uefi);
        assert_eq!(info.efi64_system_table(), None);
        let bytes = build(&[(tag_type::EFI64_SYSTEM_TABLE, 0x7f9e_e018u64.to_le_bytes().to_vec())]);
        assert_eq!(BootInfo::parse(&bytes).unwrap().efi64_system_table(), Some(0x7f9e_e018));
    }

    #[test]
    fn the_stubs_tag_says_what_it_found_of_secure_boot() {
        let tag = |flags: u32| {
            let mut payload = flags.to_le_bytes().to_vec();
            payload.extend_from_slice(&[0; 4]);
            build(&[(tag_type::COMMAND_LINE, c_string("")), (tag_type::DUKOVO, payload)])
        };
        let bytes = tag(secure_boot::ON | secure_boot::DEPLOYED_MODE);
        let found = BootInfo::parse(&bytes).unwrap().secure_boot();
        let on = SecureBoot { on: true, deployed_mode: true, ..SecureBoot::default() };
        assert_eq!(found, Some(on));
        let bytes = tag(secure_boot::SETUP_MODE);
        let found = BootInfo::parse(&bytes).unwrap().secure_boot();
        assert_eq!(found, Some(SecureBoot { setup_mode: true, ..SecureBoot::default() }));
        let bytes = tag(secure_boot::READ_FAILED);
        let found = BootInfo::parse(&bytes).unwrap().secure_boot();
        assert_eq!(found, Some(SecureBoot { read_failed: true, ..SecureBoot::default() }));
        // GRUB's information has no such tag, and a tag too short for its
        // flags says nothing.
        let grub = build(&[(tag_type::BOOT_LOADER_NAME, c_string("GRUB 2.12"))]);
        assert_eq!(BootInfo::parse(&grub).unwrap().secure_boot(), None);
        let short = build(&[(tag_type::DUKOVO, vec![1, 0])]);
        assert_eq!(BootInfo::parse(&short).unwrap().secure_boot(), None);
    }

    #[test]
    fn no_efi_tags_means_bios() {
        let bytes = build(&[(tag_type::COMMAND_LINE, c_string(""))]);
        let info = BootInfo::parse(&bytes).unwrap();
        assert_eq!(info.firmware(), Firmware::Bios);
        assert_eq!(info.command_line(), Some(""));
        assert_eq!(info.boot_loader_name(), None);
    }

    #[test]
    fn sums_usable_memory() {
        let bytes = build(&[(
            tag_type::MEMORY_MAP,
            memory_map(&[(0, 0x9f000, 1), (0x9f000, 0x1000, 2), (0x100000, 0x7ef0000, 1)]),
        )]);
        let info = BootInfo::parse(&bytes).unwrap();
        let map = info.memory_map().unwrap();
        assert_eq!(map.regions().count(), 3);
        assert_eq!(map.usable_summary(), (0x9f000 + 0x7ef0000, 2));
    }

    #[test]
    fn a_framebuffer_in_memory_is_told_from_a_cards() {
        let bytes = build(&[(
            tag_type::MEMORY_MAP,
            memory_map(&[
                (0, 0x9f000, MEMORY_AVAILABLE),
                (0x9f000, 0x1000, MEMORY_RESERVED),
                (0x10_0000, 0x3fe0_0000, MEMORY_AVAILABLE),
                (0x3ff0_0000, 0x10_0000, 3),
                (0x8000_0000, 0x1000_0000, MEMORY_RESERVED),
            ]),
        )]);
        let map = BootInfo::parse(&bytes).unwrap().memory_map().unwrap();
        let picture = |address| {
            FramebufferInfo {
                address,
                pitch: 4096,
                width: 1024,
                height: 768,
                bpp: 32,
                kind: 1,
                rgb: None,
            }
            .range()
        };
        assert_eq!(picture(0x1000), 0x1000..0x30_1000);
        // What a boot loader passes on from a firmware with no
        // framebuffer: the first three megabytes of RAM, the kernel in
        // them.
        assert!(map.names_memory_in(&picture(0)));
        assert!(map.names_memory_in(&picture(0x9_0000)));
        // The end of the picture is in ACPI's tables.
        assert!(map.names_memory_in(&picture(0x3fd0_0000 + 0x1f_f000)));
        // A card's memory: outside the map, or reserved in it.
        assert!(!map.names_memory_in(&picture(0xfd00_0000)));
        assert!(!map.names_memory_in(&picture(0x8000_0000)));
        assert!(!map.names_memory_in(&picture(0x4000_0000)));
        // The text screen, between the low memory and the firmware's.
        assert!(!map.names_memory_in(&(0xb_8000..0xb_8fa0)));
        assert!(!map.names_memory_in(&(0..0)));
    }

    #[test]
    fn reads_framebuffer_rsdp_and_modules() {
        let mut fb = Vec::new();
        fb.extend_from_slice(&0xfd00_0000u64.to_le_bytes());
        for value in [5120u32, 1280, 800] {
            fb.extend_from_slice(&value.to_le_bytes());
        }
        fb.extend_from_slice(&[32, framebuffer_type::RGB, 0, 0, 16, 8, 8, 8, 0, 8]);
        let mut module = Vec::new();
        module.extend_from_slice(&0x0010_0000u32.to_le_bytes());
        module.extend_from_slice(&0x0010_2000u32.to_le_bytes());
        module.extend_from_slice(&c_string("microcode"));
        let bytes = build(&[
            (tag_type::FRAMEBUFFER, fb),
            (tag_type::ACPI_OLD_RSDP, b"RSD PTR v1".to_vec()),
            (tag_type::ACPI_NEW_RSDP, b"RSD PTR v2".to_vec()),
            (tag_type::MODULE, module),
        ]);
        let info = BootInfo::parse(&bytes).unwrap();
        let fb = info.framebuffer().unwrap();
        assert_eq!(
            (fb.address, fb.pitch, fb.width, fb.height, fb.bpp),
            (0xfd00_0000, 5120, 1280, 800, 32)
        );
        assert_eq!(fb.rgb, Some([(16, 8), (8, 8), (0, 8)]));
        assert_eq!(info.acpi_rsdp(), Some(&b"RSD PTR v2"[..]));
        let modules: Vec<_> = info.modules().collect();
        assert_eq!(
            modules,
            [Module { start: 0x0010_0000, end: 0x0010_2000, command_line: "microcode" }]
        );
    }

    /// An EFI memory map tag's payload: descriptors of `size` bytes and
    /// `version`, from (type, start, pages, attributes).
    fn efi_memory_map(size: u32, version: u32, descriptors: &[(u32, u64, u64, u64)]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&size.to_le_bytes());
        v.extend_from_slice(&version.to_le_bytes());
        for &(kind, start, pages, attributes) in descriptors {
            let first = v.len();
            v.extend_from_slice(&kind.to_le_bytes());
            v.extend_from_slice(&0u32.to_le_bytes());
            v.extend_from_slice(&start.to_le_bytes());
            // The virtual address, which the parser leaves out.
            v.extend_from_slice(&0xdead_beefu64.to_le_bytes());
            v.extend_from_slice(&pages.to_le_bytes());
            v.extend_from_slice(&attributes.to_le_bytes());
            v.resize(first + size as usize, 0xee);
        }
        v
    }

    #[test]
    fn reads_the_efi_memory_map() {
        const RT: u64 = EfiMemoryDescriptor::RUNTIME;
        // Firmware gives 48-byte descriptors, longer than the fields.
        let bytes = build(&[(
            tag_type::EFI_MEMORY_MAP,
            efi_memory_map(
                48,
                1,
                &[
                    (efi_memory_type::CONVENTIONAL, 0x10_0000, 0x100, 0xf),
                    (efi_memory_type::RUNTIME_SERVICES_CODE, 0x7f9e_0000, 0x10, RT | 0xf),
                    (efi_memory_type::MEMORY_MAPPED_IO, 0xffc0_0000, 0x400, RT | 1),
                ],
            ),
        )]);
        let info = BootInfo::parse(&bytes).unwrap();
        assert_eq!(info.firmware(), Firmware::Uefi);
        let descriptors: Vec<_> = info.efi_memory_map().unwrap().descriptors().collect();
        assert_eq!(descriptors.len(), 3);
        assert!(!descriptors[0].is_runtime());
        assert_eq!(
            descriptors[1],
            EfiMemoryDescriptor {
                kind: efi_memory_type::RUNTIME_SERVICES_CODE,
                physical_start: 0x7f9e_0000,
                pages: 0x10,
                attributes: RT | 0xf,
            }
        );
        assert!(descriptors[1].is_runtime());
        assert_eq!(descriptors[1].range(), Some(0x7f9e_0000..0x7f9f_0000));
        assert_eq!(descriptors[2].range(), Some(0xffc0_0000..0x1_0000_0000));
    }

    #[test]
    fn refuses_efi_memory_maps_it_cannot_read() {
        let map = |size, version| {
            let payload = efi_memory_map(size, version, &[(7, 0, 1, 0)]);
            BootInfo::parse(&build(&[(tag_type::EFI_MEMORY_MAP, payload)]))
                .unwrap()
                .efi_memory_map()
                .is_some()
        };
        assert!(map(40, 1));
        // A descriptor shorter than its fields, or of another version.
        assert!(!map(32, 1));
        assert!(!map(48, 2));
        // No tag at all, as under BIOS.
        assert!(BootInfo::parse(&build(&[])).unwrap().efi_memory_map().is_none());
        // A range past the top of the address space.
        let past = EfiMemoryDescriptor {
            kind: 5,
            physical_start: u64::MAX - 4095,
            pages: 2,
            attributes: EfiMemoryDescriptor::RUNTIME,
        };
        assert_eq!(past.range(), None);
    }

    #[test]
    fn rejects_bad_headers() {
        assert_eq!(BootInfo::parse(&[0; 4]).unwrap_err(), Error::TooShort);
        let mut bytes = build(&[]);
        bytes.push(0);
        assert_eq!(
            BootInfo::parse(&bytes).unwrap_err(),
            Error::SizeMismatch { recorded: 16, actual: 17 }
        );
    }

    #[test]
    fn stops_at_truncated_tag() {
        let mut bytes = build(&[(tag_type::COMMAND_LINE, c_string("x"))]);
        // Claim the first tag is far larger than the structure.
        bytes[12..16].copy_from_slice(&4096u32.to_le_bytes());
        let info = BootInfo::parse(&bytes).unwrap();
        assert_eq!(info.tags().count(), 0);
    }

    #[test]
    fn ignores_undersized_memory_map_entries() {
        let mut payload = memory_map(&[(0, 4096, 1)]);
        payload[0..4].copy_from_slice(&16u32.to_le_bytes());
        let bytes = build(&[(tag_type::MEMORY_MAP, payload)]);
        let info = BootInfo::parse(&bytes).unwrap();
        assert!(info.memory_map().is_none());
    }
}
