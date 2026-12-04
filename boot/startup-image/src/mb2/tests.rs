// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use radix_bootinfo::{BootInfo, EfiMemoryDescriptor, Firmware, MemoryRegion, framebuffer_type};

/// The Dukovo tag's number, as a list of tag types gives it.
const DUKOVO: u32 = radix_bootinfo::tag_type::DUKOVO;

use super::*;
use crate::framebuffer::{Field, Rgb};
use crate::memory;

/// Firmware may make descriptors longer than the fields UEFI defines, which
/// the kernel's parser allows, so the tests use 48 bytes.
const DESCRIPTOR_SIZE: usize = 48;
const RUNTIME: u64 = 1 << 63;

/// `EFI_MEMORY_DESCRIPTOR` for `kind` from `start` for `pages` 4 KiB pages,
/// in the 48 bytes the firmware gives, the last 8 of which UEFI does not
/// define.
fn descriptor(kind: u32, start: u64, pages: u64, attributes: u64) -> [u8; DESCRIPTOR_SIZE] {
    let mut bytes = [0xee; DESCRIPTOR_SIZE];
    bytes[..4].copy_from_slice(&kind.to_le_bytes());
    bytes[4..8].copy_from_slice(&[0; 4]);
    bytes[8..16].copy_from_slice(&start.to_le_bytes());
    // The virtual address, which the kernel never reads.
    bytes[16..24].copy_from_slice(&0xdead_beef_u64.to_le_bytes());
    bytes[24..32].copy_from_slice(&pages.to_le_bytes());
    bytes[32..40].copy_from_slice(&attributes.to_le_bytes());
    bytes
}

/// A memory map like a small machine's: low memory, the kernel's range, the
/// loader's, which touches the boot services' memory before it, the
/// firmware's runtime code, and the ACPI tables.
fn map() -> Vec<u8> {
    [
        descriptor(memory::EFI_CONVENTIONAL_MEMORY, 0x1000, 0x9e, 0xf),
        descriptor(memory::EFI_BOOT_SERVICES_DATA, 0x10_0000, 0x200, 0xf),
        descriptor(memory::EFI_LOADER_DATA, 0x30_0000, 0x40, 0xf),
        descriptor(memory::EFI_RUNTIME_SERVICES_CODE, 0x7f00_0000, 0x10, RUNTIME | 0xf),
        descriptor(memory::EFI_ACPI_RECLAIM_MEMORY, 0x7f10_0000, 0x8, 0xf),
    ]
    .concat()
}

fn efi_map(bytes: &[u8]) -> EfiMap<'_> {
    EfiMap { descriptor_size: DESCRIPTOR_SIZE as u32, version: 1, bytes }
}

/// The ACPI 2.0 RSDP's 36 bytes, with a signature and a length field.
fn rsdp_v2() -> Vec<u8> {
    let mut rsdp = vec![0x52; 36];
    rsdp[..8].copy_from_slice(b"RSD PTR ");
    rsdp[20..24].copy_from_slice(&36u32.to_le_bytes());
    rsdp
}

fn framebuffer() -> Framebuffer {
    Framebuffer {
        address: 0xfd00_0000,
        pitch: 7680,
        width: 1920,
        height: 1080,
        rgb: Rgb {
            red: Field { position: 16, size: 8 },
            green: Field { position: 8, size: 8 },
            blue: Field { position: 0, size: 8 },
        },
    }
}

fn bare(map: &[u8]) -> Parts<'_> {
    Parts {
        command_line: "",
        loader_name: "",
        modules: &[],
        framebuffer: None,
        rsdp_v1: None,
        rsdp_v2: None,
        system_table: 0x7fe0_0000,
        efi_map: efi_map(map),
        secure_boot: SecureBoot::default(),
    }
}

/// The boot information of `parts`, as the stub writes it, in a buffer of
/// the size `size` gives. What the merge of tag 6 leaves of that is zero.
fn written(parts: &Parts<'_>) -> Vec<u8> {
    let mut out = vec![0xaa; size(parts, parts.efi_map.bytes.len())];
    let length = write(&mut out, parts).unwrap();
    assert!(length <= out.len());
    assert!(out[length..].iter().all(|&byte| byte == 0));
    out.truncate(length);
    out
}

/// The regions of tag 6 as the kernel's parser reads them.
fn regions(info: &BootInfo<'_>) -> Vec<MemoryRegion> {
    info.memory_map().unwrap().regions().collect()
}

fn region(base: u64, length: u64, kind: u32) -> MemoryRegion {
    MemoryRegion { base, length, kind }
}

/// Each tag's type, its first byte, and its size field; checks that every
/// tag starts on 8 bytes, that the bytes between a tag and the next are zero,
/// and that the end tag is the last.
fn walk(info: &[u8]) -> Vec<(u32, usize, usize)> {
    let word = |at: usize| u32::from_le_bytes(info[at..at + 4].try_into().unwrap());
    assert_eq!(word(0) as usize, info.len());
    assert_eq!(word(4), 0);
    let mut tags = Vec::new();
    let mut at = 8;
    loop {
        assert_eq!(at % 8, 0);
        let (kind, tag_size) = (word(at), word(at + 4) as usize);
        tags.push((kind, at, tag_size));
        let next = (at + tag_size + 7) & !7;
        assert!(info[at + tag_size..next.min(info.len())].iter().all(|&byte| byte == 0));
        if kind == 0 {
            assert_eq!((tag_size, next), (8, info.len()));
            return tags;
        }
        at = next;
    }
}

#[test]
fn mb2_read_back_by_the_kernel() {
    let map = map();
    let rsdp_v2 = rsdp_v2();
    let rsdp_v1 = *b"RSD PTR \x11\x22\x33\x44\x55\x66\x00\x80\x00\x00\x00\x00";
    let modules = [
        Module { start: 0x400_0000, end: 0x400_1234, word: "bootfs" },
        Module { start: 0x400_2000, end: 0x400_3000, word: "microcode" },
        Module { start: 0x400_3000, end: 0x400_3000, word: "empty" },
    ];
    let parts = Parts {
        command_line: "loader=dukovo image=1.2.0 live -- quiet",
        loader_name: "Dukovo boot manager 1.2.0",
        modules: &modules,
        framebuffer: Some(framebuffer()),
        rsdp_v1: Some(rsdp_v1),
        rsdp_v2: Some(&rsdp_v2),
        system_table: 0x7fe0_1000,
        efi_map: efi_map(&map),
        secure_boot: SecureBoot { on: true, deployed_mode: true, ..SecureBoot::default() },
    };
    let needed = size(&parts, map.len());
    let mut out = vec![0xaa; needed + 64];
    let length = write(&mut out, &parts).unwrap();
    // The boot services' and the loader's memory touch, and are one entry of
    // tag 6, so the information is one entry shorter than `size` says. What
    // is left of that is zero, and nothing is written past it.
    assert_eq!(length, needed - MEMORY_ENTRY_SIZE);
    assert!(out[length..needed].iter().all(|&byte| byte == 0));
    assert!(out[needed..].iter().all(|&byte| byte == 0xaa));

    let info = BootInfo::parse(&out[..length]).unwrap();
    let kinds: Vec<u32> = info.tags().map(|tag| tag.typ).collect();
    assert_eq!(kinds, [1, 2, 3, 3, 3, 6, 8, 12, 14, 15, 17, DUKOVO]);
    assert_eq!(walk(&out[..length]).len(), kinds.len() + 1);
    assert_eq!(info.command_line(), Some("loader=dukovo image=1.2.0 live -- quiet"));
    assert_eq!(info.boot_loader_name(), Some("Dukovo boot manager 1.2.0"));
    assert_eq!(info.firmware(), Firmware::Uefi);

    let found: Vec<(u32, u32, &str)> =
        info.modules().map(|module| (module.start, module.end, module.command_line)).collect();
    assert_eq!(
        found,
        [
            (0x400_0000, 0x400_1234, "bootfs"),
            (0x400_2000, 0x400_3000, "microcode"),
            (0x400_3000, 0x400_3000, "empty")
        ]
    );

    // Tag 6: each descriptor, its type as GRUB gives it and its pages in
    // bytes, the two that touch as one.
    assert_eq!(
        regions(&info),
        [
            region(0x1000, 0x9e000, MEMORY_AVAILABLE),
            region(0x10_0000, 0x20_0000 + 0x4_0000, MEMORY_AVAILABLE),
            region(0x7f00_0000, 0x1_0000, MEMORY_FIRMWARE_CODE),
            region(0x7f10_0000, 0x8000, MEMORY_ACPI_RECLAIMABLE),
        ]
    );
    assert_eq!(info.memory_map().unwrap().usable_summary(), (0x9e000 + 0x20_0000 + 0x4_0000, 2));

    let screen = info.framebuffer().unwrap();
    assert_eq!(
        (screen.address, screen.pitch, screen.width, screen.height, screen.bpp, screen.kind),
        (0xfd00_0000, 7680, 1920, 1080, 32, framebuffer_type::RGB)
    );
    assert_eq!(screen.rgb, Some([(16, 8), (8, 8), (0, 8)]));
    // The kernel takes the newer RSDP when there are both, and the older one
    // alone otherwise.
    assert_eq!(info.acpi_rsdp(), Some(&rsdp_v2[..]));
    assert_eq!(info.tag(14).unwrap().data, rsdp_v1);
    assert_eq!(info.efi64_system_table(), Some(0x7fe0_1000));

    // Tag 17 is the map as the firmware gave it, runtime bit included, in
    // descriptors of the size the firmware uses.
    let efi = info.efi_memory_map().unwrap();
    let descriptors: Vec<EfiMemoryDescriptor> = efi.descriptors().collect();
    assert_eq!(descriptors.len(), 5);
    assert_eq!(descriptors[3].kind, memory::EFI_RUNTIME_SERVICES_CODE);
    assert_eq!(descriptors[3].physical_start, 0x7f00_0000);
    assert_eq!(descriptors[3].pages, 0x10);
    assert!(descriptors[3].is_runtime());
    assert!(!descriptors[0].is_runtime());
    assert_eq!(info.tag(17).unwrap().data.len(), 8 + map.len());
    assert_eq!(&info.tag(17).unwrap().data[8..], &map[..]);

    let secure_boot = info.secure_boot().unwrap();
    assert!(secure_boot.on && secure_boot.deployed_mode);
    assert!(!secure_boot.setup_mode && !secure_boot.read_failed);
    assert_eq!(info.tag(DUKOVO).unwrap().data, [0b101, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn mb2_the_dukovo_tag_carries_each_bit_the_kernel_reads() {
    let map = map();
    let each = [
        SecureBoot { on: true, ..SecureBoot::default() },
        SecureBoot { setup_mode: true, ..SecureBoot::default() },
        SecureBoot { deployed_mode: true, ..SecureBoot::default() },
        SecureBoot { read_failed: true, ..SecureBoot::default() },
        SecureBoot::default(),
    ];
    for secure_boot in each {
        let out = written(&Parts { secure_boot, ..bare(&map) });
        let read = BootInfo::parse(&out).unwrap().secure_boot().unwrap();
        let read = SecureBoot {
            on: read.on,
            setup_mode: read.setup_mode,
            deployed_mode: read.deployed_mode,
            read_failed: read.read_failed,
        };
        assert_eq!(read, secure_boot);
    }
}

#[test]
fn mb2_leaves_out_what_the_machine_does_not_have() {
    let map = map();
    let parts = Parts {
        command_line: "loader=dukovo",
        loader_name: "Dukovo boot manager 1.2.0",
        ..bare(&map)
    };
    let out = written(&parts);
    let info = BootInfo::parse(&out).unwrap();
    assert_eq!(info.tags().map(|tag| tag.typ).collect::<Vec<_>>(), [1, 2, 6, 12, 17, DUKOVO]);
    assert_eq!(info.modules().count(), 0);
    assert_eq!(info.framebuffer(), None);
    assert_eq!(info.acpi_rsdp(), None);
    assert_eq!(info.efi64_system_table(), Some(0x7fe0_0000));
    // Only the old RSDP: the kernel finds it.
    let only_old = Parts { rsdp_v1: Some([7; 20]), ..parts };
    let out = written(&only_old);
    let info = BootInfo::parse(&out).unwrap();
    assert_eq!(info.acpi_rsdp(), Some(&[7u8; 20][..]));
    assert_eq!(info.tags().map(|tag| tag.typ).collect::<Vec<_>>(), [1, 2, 6, 12, 14, 17, DUKOVO]);
}

#[test]
fn mb2_tags_are_padded_whatever_their_lengths() {
    let map = map();
    // Every length of a string, so that every padding from 0 to 7 occurs.
    for length in 0..16 {
        let text = "x".repeat(length);
        let modules = [Module { start: 1, end: 2, word: &text }];
        let parts =
            Parts { command_line: &text, loader_name: &text, modules: &modules, ..bare(&map) };
        let out = written(&parts);
        let tags = walk(&out);
        assert_eq!(
            tags.iter().map(|&(kind, ..)| kind).collect::<Vec<_>>(),
            [1, 2, 3, 6, 12, 17, DUKOVO, 0]
        );
        let info = BootInfo::parse(&out).unwrap();
        assert_eq!(info.command_line(), Some(text.as_str()));
        assert_eq!(info.boot_loader_name(), Some(text.as_str()));
        assert_eq!(info.modules().next().unwrap().command_line, text);
    }
}

#[test]
fn mb2_a_buffer_with_room_to_spare_is_written_as_the_map_is() {
    // The stub sizes the buffer for descriptors the end of boot services may
    // add, then writes the final map into it.
    let map = map();
    let parts = bare(&map);
    let spare = 4 * DESCRIPTOR_SIZE;
    let room = size(&parts, map.len() + spare);
    assert_eq!(room, size(&parts, map.len()) + 4 * (MEMORY_ENTRY_SIZE + DESCRIPTOR_SIZE));
    let mut out = vec![0xaa; room];
    let length = write(&mut out, &parts).unwrap();
    // One entry fewer than the map has descriptors, as two of them touch.
    assert_eq!(length, size(&parts, map.len()) - MEMORY_ENTRY_SIZE);
    assert!(length < room);
    let info = BootInfo::parse(&out[..length]).unwrap();
    assert_eq!(info.memory_map().unwrap().regions().count(), 4);
    assert_eq!(info.efi_memory_map().unwrap().descriptors().count(), 5);
    // The buffer is zero from the end of the information to `size`, and
    // as it was after.
    let needed = size(&parts, map.len());
    assert!(out[length..needed].iter().all(|&byte| byte == 0));
    assert!(out[needed..].iter().all(|&byte| byte == 0xaa));
}

#[test]
fn mb2_a_map_with_no_descriptors_or_a_partial_one() {
    let parts = bare(&[]);
    let out = written(&parts);
    let info = BootInfo::parse(&out).unwrap();
    assert_eq!(info.memory_map().unwrap().regions().count(), 0);
    assert_eq!(info.efi_memory_map().unwrap().descriptors().count(), 0);
    // Bytes that do not make a whole descriptor are carried in tag 17 and
    // make no entry in tag 6, as the kernel's parser counts them.
    let mut map = map();
    map.extend_from_slice(&[9; 10]);
    let parts = bare(&map);
    let out = written(&parts);
    let info = BootInfo::parse(&out).unwrap();
    assert_eq!(info.memory_map().unwrap().regions().count(), 4);
    assert_eq!(info.efi_memory_map().unwrap().descriptors().count(), 5);
    assert_eq!(info.tag(17).unwrap().data.len(), 8 + map.len());
}

#[test]
fn mb2_basic_types() {
    // GRUB 2.12's table, `grub_efi_mmap_iterate`, for the 15 types of UEFI
    // 2.10 and then those past them.
    let table = [
        (memory::EFI_RESERVED_MEMORY_TYPE, MEMORY_RESERVED),
        (memory::EFI_LOADER_CODE, MEMORY_AVAILABLE),
        (memory::EFI_LOADER_DATA, MEMORY_AVAILABLE),
        (memory::EFI_BOOT_SERVICES_CODE, MEMORY_AVAILABLE),
        (memory::EFI_BOOT_SERVICES_DATA, MEMORY_AVAILABLE),
        (memory::EFI_RUNTIME_SERVICES_CODE, MEMORY_FIRMWARE_CODE),
        (memory::EFI_RUNTIME_SERVICES_DATA, MEMORY_RESERVED),
        (memory::EFI_CONVENTIONAL_MEMORY, MEMORY_AVAILABLE),
        (memory::EFI_UNUSABLE_MEMORY, MEMORY_DEFECTIVE),
        (memory::EFI_ACPI_RECLAIM_MEMORY, MEMORY_ACPI_RECLAIMABLE),
        (memory::EFI_ACPI_MEMORY_NVS, MEMORY_ACPI_NVS),
        (memory::EFI_MEMORY_MAPPED_IO, MEMORY_RESERVED),
        (memory::EFI_MEMORY_MAPPED_IO_PORT_SPACE, MEMORY_RESERVED),
        (memory::EFI_PAL_CODE, MEMORY_RESERVED),
        (memory::EFI_PERSISTENT_MEMORY, MEMORY_PERSISTENT),
        (memory::EFI_UNACCEPTED_MEMORY_TYPE, MEMORY_RESERVED),
        (16, MEMORY_RESERVED),
        (0x7fff_ffff, MEMORY_RESERVED),
        (0x8000_0000, MEMORY_RESERVED),
        (u32::MAX, MEMORY_RESERVED),
    ];
    for (efi_type, basic) in table {
        assert_eq!(basic_type(efi_type), basic, "EFI type {efi_type}");
    }
    assert_eq!(
        [
            MEMORY_AVAILABLE,
            MEMORY_RESERVED,
            MEMORY_ACPI_RECLAIMABLE,
            MEMORY_ACPI_NVS,
            MEMORY_DEFECTIVE
        ],
        [1, 2, 3, 4, 5]
    );
    assert_eq!((MEMORY_PERSISTENT, MEMORY_FIRMWARE_CODE), (7, 20));
    // The kernel counts as usable what `basic_type` says is available, and
    // nothing else: one descriptor of 4 KiB for each type gives five regions
    // of memory the kernel may use, though the map holds sixteen. A page
    // lies between each, so that none of them merge.
    let map: Vec<u8> = (0..=15u32)
        .flat_map(|kind| descriptor(kind, 0x10_0000 + u64::from(kind) * 0x2000, 1, 0xf))
        .collect();
    let out = written(&bare(&map));
    let info = BootInfo::parse(&out).unwrap();
    let regions = info.memory_map().unwrap();
    assert_eq!(regions.regions().count(), 16);
    assert_eq!(regions.usable_summary(), (5 * 4096, 5));
    for (kind, region) in (0..=15u32).zip(regions.regions()) {
        assert_eq!(region.kind, basic_type(kind));
        assert_eq!(region.base, 0x10_0000 + u64::from(kind) * 0x2000);
        assert_eq!(region.length, 4096);
    }
}

#[test]
fn mb2_too_small() {
    let map = map();
    let parts = Parts {
        command_line: "loader=dukovo",
        loader_name: "Dukovo boot manager 1.2.0",
        ..bare(&map)
    };
    let needed = size(&parts, map.len());
    // One byte short, and nothing at all; the buffer is left as it was.
    let mut out = vec![0xaa; needed - 1];
    assert_eq!(write(&mut out, &parts), Err(Mb2Error::TooSmall));
    assert!(out.iter().all(|&byte| byte == 0xaa));
    assert_eq!(write(&mut [], &parts), Err(Mb2Error::TooSmall));
    // Exactly enough; the information is shorter than that by the entry the
    // merge of two touching descriptors saves.
    let mut out = vec![0xaa; needed];
    assert_eq!(write(&mut out, &parts), Ok(needed - MEMORY_ENTRY_SIZE));
    // Each part adds to the size, so a buffer for fewer parts is too small.
    let modules = [Module { start: 1, end: 2, word: "bootfs" }];
    let more = Parts { modules: &modules, framebuffer: Some(framebuffer()), ..parts };
    assert!(size(&more, map.len()) > needed);
    assert_eq!(write(&mut out, &more), Err(Mb2Error::TooSmall));
}

#[test]
fn mb2_refuses_descriptors_the_kernel_would_not_read() {
    let map = map();
    let mut out = vec![0; 4096];
    for descriptor_size in [0, 1, 32, 39] {
        let parts = Parts { efi_map: EfiMap { descriptor_size, ..efi_map(&map) }, ..bare(&map) };
        assert_eq!(write(&mut out, &parts), Err(Mb2Error::BadEfiMap), "size {descriptor_size}");
        // Sizing such a map gives a number and does not panic.
        let _ = size(&parts, map.len());
    }
    // The least the kernel reads is allowed.
    let parts = Parts { efi_map: EfiMap { descriptor_size: 40, ..efi_map(&[]) }, ..bare(&[]) };
    assert!(write(&mut out, &parts).is_ok());
}

#[test]
fn mb2_errors_say_what_is_wrong() {
    assert_eq!(Mb2Error::TooSmall.to_string(), "the buffer for the boot information is too small");
    assert_eq!(
        Mb2Error::BadEfiMap.to_string(),
        "the firmware's memory map has descriptors smaller than 40 bytes"
    );
    assert_eq!(Mb2Error::TooLarge.to_string(), "the boot information would be larger than 4 GiB");
}

#[test]
fn mb2_touching_same_type_descriptors_are_one_region() {
    // Boot services' code, the loader's code and data and free memory, side
    // by side: each is available to the kernel, as GRUB says.
    let map = [
        descriptor(memory::EFI_BOOT_SERVICES_CODE, 0x10_0000, 0x10, 0xf),
        descriptor(memory::EFI_LOADER_DATA, 0x11_0000, 0x20, 0xf),
        descriptor(memory::EFI_BOOT_SERVICES_DATA, 0x13_0000, 0x30, 0xf),
        descriptor(memory::EFI_CONVENTIONAL_MEMORY, 0x16_0000, 0x40, 0xf),
        descriptor(memory::EFI_LOADER_CODE, 0x1a_0000, 0x50, 0xf),
    ]
    .concat();
    let out = written(&bare(&map));
    let info = BootInfo::parse(&out).unwrap();
    assert_eq!(regions(&info), [region(0x10_0000, 0xf_0000, MEMORY_AVAILABLE)]);
    // Types that differ in EFI and agree in tag 6 merge too: memory-mapped
    // I/O and PAL code are both reserved.
    let map = [
        descriptor(memory::EFI_MEMORY_MAPPED_IO, 0x8000_0000, 0x100, 0xf),
        descriptor(memory::EFI_PAL_CODE, 0x8010_0000, 0x100, 0xf),
        descriptor(memory::EFI_RESERVED_MEMORY_TYPE, 0x8020_0000, 0x100, 0xf),
    ]
    .concat();
    let out = written(&bare(&map));
    let info = BootInfo::parse(&out).unwrap();
    assert_eq!(regions(&info), [region(0x8000_0000, 0x30_0000, MEMORY_RESERVED)]);
    // Tag 17 is the firmware's map as it was, however tag 6 came out.
    assert_eq!(&info.tag(17).unwrap().data[8..], &map[..]);
    assert_eq!(info.efi_memory_map().unwrap().descriptors().count(), 3);
}

#[test]
fn mb2_a_gap_or_another_type_splits_regions() {
    let free = |start, pages| descriptor(memory::EFI_CONVENTIONAL_MEMORY, start, pages, 0xf);
    // A gap of one page between two descriptors of one type.
    let map = [free(0x10_0000, 0x10), free(0x11_1000, 0x10)].concat();
    let out = written(&bare(&map));
    let info = BootInfo::parse(&out).unwrap();
    assert_eq!(
        regions(&info),
        [
            region(0x10_0000, 0x1_0000, MEMORY_AVAILABLE),
            region(0x11_1000, 0x1_0000, MEMORY_AVAILABLE),
        ]
    );
    // ACPI tables between free memory: three entries, the middle one's type
    // its own.
    let map = [
        free(0x20_0000, 0x10),
        descriptor(memory::EFI_ACPI_RECLAIM_MEMORY, 0x21_0000, 0x4, 0xf),
        free(0x21_4000, 0x10),
    ]
    .concat();
    let out = written(&bare(&map));
    let info = BootInfo::parse(&out).unwrap();
    assert_eq!(
        regions(&info),
        [
            region(0x20_0000, 0x1_0000, MEMORY_AVAILABLE),
            region(0x21_0000, 0x4000, MEMORY_ACPI_RECLAIMABLE),
            region(0x21_4000, 0x1_0000, MEMORY_AVAILABLE),
        ]
    );
    // Descriptors that overlap are left as they are: the kernel merges those.
    let map = [free(0x30_0000, 0x10), free(0x30_8000, 0x10)].concat();
    let out = written(&bare(&map));
    let info = BootInfo::parse(&out).unwrap();
    assert_eq!(
        regions(&info),
        [
            region(0x30_0000, 0x1_0000, MEMORY_AVAILABLE),
            region(0x30_8000, 0x1_0000, MEMORY_AVAILABLE),
        ]
    );
}

#[test]
fn mb2_unsorted_descriptors_are_merged_in_address_order() {
    let map = [
        descriptor(memory::EFI_CONVENTIONAL_MEMORY, 0x12_0000, 0x10, 0xf),
        descriptor(memory::EFI_ACPI_MEMORY_NVS, 0x40_0000, 0x4, 0xf),
        descriptor(memory::EFI_BOOT_SERVICES_DATA, 0x11_0000, 0x10, 0xf),
        descriptor(memory::EFI_LOADER_DATA, 0x10_0000, 0x10, 0xf),
        descriptor(memory::EFI_CONVENTIONAL_MEMORY, 0x1000, 0x9e, 0xf),
    ]
    .concat();
    let out = written(&bare(&map));
    let info = BootInfo::parse(&out).unwrap();
    assert_eq!(
        regions(&info),
        [
            region(0x1000, 0x9e000, MEMORY_AVAILABLE),
            region(0x10_0000, 0x3_0000, MEMORY_AVAILABLE),
            region(0x40_0000, 0x4000, MEMORY_ACPI_NVS),
        ]
    );
    // Tag 17 keeps the order the firmware gave.
    let kinds: Vec<u32> = info.efi_memory_map().unwrap().descriptors().map(|d| d.kind).collect();
    assert_eq!(
        kinds,
        [
            memory::EFI_CONVENTIONAL_MEMORY,
            memory::EFI_ACPI_MEMORY_NVS,
            memory::EFI_BOOT_SERVICES_DATA,
            memory::EFI_LOADER_DATA,
            memory::EFI_CONVENTIONAL_MEMORY,
        ]
    );
}

#[test]
fn mb2_a_descriptor_of_no_pages_is_no_region_and_keeps_none_apart() {
    let map = [
        descriptor(memory::EFI_CONVENTIONAL_MEMORY, 0x10_0000, 0x10, 0xf),
        descriptor(memory::EFI_ACPI_MEMORY_NVS, 0x11_0000, 0, 0xf),
        descriptor(memory::EFI_LOADER_DATA, 0x11_0000, 0x10, 0xf),
    ]
    .concat();
    let out = written(&bare(&map));
    let info = BootInfo::parse(&out).unwrap();
    assert_eq!(regions(&info), [region(0x10_0000, 0x2_0000, MEMORY_AVAILABLE)]);
    assert_eq!(info.efi_memory_map().unwrap().descriptors().count(), 3);
}

#[test]
fn mb2_a_map_of_many_touching_descriptors_stays_within_the_kernels_regions() {
    // 400 descriptors of one type side by side, as boot services' memory
    // often is: one entry, where the kernel keeps only the first 128.
    let map: Vec<u8> = (0..400u64)
        .flat_map(|n| {
            let kind =
                if n % 2 == 0 { memory::EFI_BOOT_SERVICES_DATA } else { memory::EFI_LOADER_DATA };
            descriptor(kind, 0x10_0000 + n * 0x1000, 1, 0xf)
        })
        .collect();
    let out = written(&bare(&map));
    let info = BootInfo::parse(&out).unwrap();
    assert_eq!(regions(&info), [region(0x10_0000, 400 * 0x1000, MEMORY_AVAILABLE)]);
    assert_eq!(info.efi_memory_map().unwrap().descriptors().count(), 400);
}
