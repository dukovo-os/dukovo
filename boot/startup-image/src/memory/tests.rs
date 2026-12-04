// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

const MIB: u64 = 1 << 20;

fn descriptor(kind: u32, start: u64, pages: u64) -> Descriptor {
    Descriptor { kind, start, pages }
}

/// A run of memory from `start` to `end`, both multiples of 4 KiB.
fn run(kind: u32, start: u64, end: u64) -> Descriptor {
    descriptor(kind, start, (end - start) / 4096)
}

fn piece(start: u64, end: u64) -> Piece {
    Piece { start, pages: (end - start) / 4096 }
}

#[test]
fn memory_types_are_numbered_as_uefi_numbers_them() {
    // UEFI 2.10, section 7.2, in the order the specification lists them.
    assert_eq!(
        [
            EFI_RESERVED_MEMORY_TYPE,
            EFI_LOADER_CODE,
            EFI_LOADER_DATA,
            EFI_BOOT_SERVICES_CODE,
            EFI_BOOT_SERVICES_DATA,
            EFI_RUNTIME_SERVICES_CODE,
            EFI_RUNTIME_SERVICES_DATA,
            EFI_CONVENTIONAL_MEMORY,
            EFI_UNUSABLE_MEMORY,
            EFI_ACPI_RECLAIM_MEMORY,
            EFI_ACPI_MEMORY_NVS,
            EFI_MEMORY_MAPPED_IO,
            EFI_MEMORY_MAPPED_IO_PORT_SPACE,
            EFI_PAL_CODE,
            EFI_PERSISTENT_MEMORY,
            EFI_UNACCEPTED_MEMORY_TYPE,
        ],
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]
    );
}

#[test]
fn memory_only_free_pieces_are_to_be_taken() {
    // The kernel from 1 MiB to 0xfbde09, which is not on a page boundary.
    let kernel = MIB..0xfb_de09;
    let map = [
        run(EFI_RESERVED_MEMORY_TYPE, 0, MIB),
        run(EFI_CONVENTIONAL_MEMORY, MIB, 3 * MIB),
        run(EFI_BOOT_SERVICES_DATA, 3 * MIB, 4 * MIB),
        run(EFI_LOADER_CODE, 4 * MIB, 5 * MIB),
        run(EFI_BOOT_SERVICES_CODE, 5 * MIB, 6 * MIB),
        run(EFI_LOADER_DATA, 6 * MIB, 7 * MIB),
        run(EFI_CONVENTIONAL_MEMORY, 7 * MIB, 0x100_0000),
        run(EFI_RUNTIME_SERVICES_DATA, 0x100_0000, 0x110_0000),
    ];
    // The range ends in the page of 0xfbde09, so 0xfbe000 is the last the
    // stub takes, and the loader's and the boot services' memory is left to
    // the copy.
    assert_eq!(
        conventional_pieces(&map, kernel),
        Ok(vec![piece(MIB, 3 * MIB), piece(7 * MIB, 0xfb_e000)])
    );
}

#[test]
fn memory_pieces_are_cut_to_the_range() {
    let map = [run(EFI_CONVENTIONAL_MEMORY, 0, 0x4000_0000)];
    assert_eq!(
        conventional_pieces(&map, 0x10_0000..0x10_1001),
        Ok(vec![piece(0x10_0000, 0x10_2000)])
    );
    // A start inside a page counts from the page's beginning.
    assert_eq!(
        conventional_pieces(&map, 0x10_0fff..0x10_1000),
        Ok(vec![piece(0x10_0000, 0x10_1000)])
    );
    assert_eq!(conventional_pieces(&map, 0x20_0000..0x20_0000), Ok(Vec::new()));
    // An end before the start is no range at all, not an error.
    let backwards = Range { start: 0x30_0000, end: 0x20_0000 };
    assert_eq!(conventional_pieces(&map, backwards), Ok(Vec::new()));
    // Memory of the loader's alone has nothing to take.
    let loader = [run(EFI_LOADER_DATA, 0, 0x1000_0000)];
    assert_eq!(conventional_pieces(&loader, MIB..2 * MIB), Ok(Vec::new()));
}

#[test]
fn memory_any_other_type_in_the_range_stops_the_start() {
    let others = [
        EFI_RESERVED_MEMORY_TYPE,
        EFI_RUNTIME_SERVICES_CODE,
        EFI_RUNTIME_SERVICES_DATA,
        EFI_UNUSABLE_MEMORY,
        EFI_ACPI_RECLAIM_MEMORY,
        EFI_ACPI_MEMORY_NVS,
        EFI_MEMORY_MAPPED_IO,
        EFI_MEMORY_MAPPED_IO_PORT_SPACE,
        EFI_PAL_CODE,
        EFI_PERSISTENT_MEMORY,
        EFI_UNACCEPTED_MEMORY_TYPE,
        0x7000_0000,
        u32::MAX,
    ];
    for kind in others {
        let map = [
            run(EFI_CONVENTIONAL_MEMORY, MIB, 2 * MIB),
            run(kind, 2 * MIB, 3 * MIB),
            run(EFI_CONVENTIONAL_MEMORY, 3 * MIB, 8 * MIB),
        ];
        assert_eq!(
            conventional_pieces(&map, MIB..4 * MIB),
            Err(Blocked { kind: Some(kind), start: 2 * MIB, end: 3 * MIB }),
            "type {kind}"
        );
    }
    // The first such piece is named, cut to the range, wherever it is in
    // the map.
    let map = [
        run(EFI_ACPI_MEMORY_NVS, 6 * MIB, 9 * MIB),
        run(EFI_MEMORY_MAPPED_IO, 0, 2 * MIB),
        run(EFI_CONVENTIONAL_MEMORY, 2 * MIB, 6 * MIB),
    ];
    assert_eq!(
        conventional_pieces(&map, MIB..8 * MIB),
        Err(Blocked { kind: Some(EFI_MEMORY_MAPPED_IO), start: MIB, end: 2 * MIB })
    );
    assert_eq!(
        conventional_pieces(&map, 2 * MIB..8 * MIB),
        Err(Blocked { kind: Some(EFI_ACPI_MEMORY_NVS), start: 6 * MIB, end: 8 * MIB })
    );
    // Memory outside the range does not matter.
    assert!(conventional_pieces(&map, 2 * MIB..6 * MIB).is_ok());
}

#[test]
fn memory_a_gap_in_the_map_stops_the_start() {
    let ok = |start, end| run(EFI_CONVENTIONAL_MEMORY, start, end);
    // At the start, in the middle, at the end, and a map with nothing in
    // the range.
    assert_eq!(
        conventional_pieces(&[ok(2 * MIB, 4 * MIB)], MIB..4 * MIB),
        Err(Blocked { kind: None, start: MIB, end: 2 * MIB })
    );
    assert_eq!(
        conventional_pieces(&[ok(MIB, 2 * MIB), ok(3 * MIB, 4 * MIB)], MIB..4 * MIB),
        Err(Blocked { kind: None, start: 2 * MIB, end: 3 * MIB })
    );
    assert_eq!(
        conventional_pieces(&[ok(MIB, 2 * MIB)], MIB..4 * MIB),
        Err(Blocked { kind: None, start: 2 * MIB, end: 4 * MIB })
    );
    assert_eq!(
        conventional_pieces(&[], MIB..2 * MIB),
        Err(Blocked { kind: None, start: MIB, end: 2 * MIB })
    );
}

#[test]
fn memory_map_order_empty_and_overlapping_descriptors_do_not_matter() {
    let map = [
        run(EFI_CONVENTIONAL_MEMORY, 3 * MIB, 5 * MIB),
        descriptor(EFI_ACPI_MEMORY_NVS, 2 * MIB, 0),
        run(EFI_CONVENTIONAL_MEMORY, MIB, 3 * MIB),
        // Inside the first, and over its end: counted once, by address.
        run(EFI_CONVENTIONAL_MEMORY, 3 * MIB + 0x1000, 3 * MIB + 0x3000),
        run(EFI_CONVENTIONAL_MEMORY, 4 * MIB, 6 * MIB),
    ];
    assert_eq!(
        conventional_pieces(&map, MIB..6 * MIB),
        Ok(vec![piece(MIB, 3 * MIB), piece(3 * MIB, 5 * MIB), piece(5 * MIB, 6 * MIB)])
    );
    // A descriptor whose end would pass the top of the address space ends
    // there.
    let top = [descriptor(EFI_CONVENTIONAL_MEMORY, u64::MAX - 0xfff, u64::MAX)];
    assert!(conventional_pieces(&top, 0..1).is_err());
}

#[test]
fn memory_blocked_says_what_and_where() {
    let blocked = Blocked { kind: Some(EFI_ACPI_MEMORY_NVS), start: 0x20_0000, end: 0x30_0000 };
    assert_eq!(
        blocked.to_string(),
        "the firmware keeps memory at 0x200000 to 0x300000 that Dukovo's kernel needs (memory type 10)"
    );
    let gap = Blocked { kind: None, ..blocked };
    assert_eq!(
        gap.to_string(),
        "the firmware has no memory at 0x200000 to 0x300000 that Dukovo's kernel needs"
    );
}
