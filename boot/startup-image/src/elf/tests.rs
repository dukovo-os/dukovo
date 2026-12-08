// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// A `PT_LOAD` header's fields. A segment's bytes in the file are `filesz`
/// of them at `offset`.
#[derive(Clone, Copy)]
struct Load {
    offset: u64,
    vaddr: u64,
    paddr: u64,
    filesz: u64,
    memsz: u64,
}

/// An ELF64 x86-64 file of `file_len` bytes with these program headers and
/// the entry `entry`. A `GNU_STACK` header comes last, as the linker puts
/// one.
fn elf(entry: u64, loads: &[Load], file_len: usize) -> Vec<u8> {
    let mut file = vec![0u8; file_len];
    file[..4].copy_from_slice(b"\x7fELF");
    file[4] = 2;
    file[5] = 1;
    file[6] = 1;
    file[16..18].copy_from_slice(&2u16.to_le_bytes());
    file[18..20].copy_from_slice(&62u16.to_le_bytes());
    file[24..32].copy_from_slice(&entry.to_le_bytes());
    file[32..40].copy_from_slice(&64u64.to_le_bytes());
    file[52..54].copy_from_slice(&64u16.to_le_bytes());
    file[54..56].copy_from_slice(&56u16.to_le_bytes());
    file[56..58].copy_from_slice(&u16::try_from(loads.len() + 1).unwrap().to_le_bytes());
    for (index, load) in loads.iter().enumerate() {
        let at = 64 + index * 56;
        file[at..at + 4].copy_from_slice(&1u32.to_le_bytes());
        file[at + 4..at + 8].copy_from_slice(&5u32.to_le_bytes());
        for (field, value) in [(8, load.offset), (16, load.vaddr), (24, load.paddr)]
            .into_iter()
            .chain([(32, load.filesz), (40, load.memsz)])
        {
            file[at + field..at + field + 8].copy_from_slice(&value.to_le_bytes());
        }
    }
    let stack = 64 + loads.len() * 56;
    file[stack..stack + 4].copy_from_slice(&0x6474_e551u32.to_le_bytes());
    file
}

/// A segment at `paddr` whose bytes are at `offset` in the file.
fn load(paddr: u64, offset: u64, filesz: u64, memsz: u64) -> Load {
    Load { offset, vaddr: paddr, paddr, filesz, memsz }
}

/// The shape of the kernel's `readelf -lW`: boot code at 1 MiB with equal
/// addresses, and the rest linked in the top 2 GiB with load addresses just
/// above it.
fn kernel_shaped() -> Vec<u8> {
    let higher_half = 0xffff_ffff_8000_0000u64;
    let mut loads = vec![
        load(MIB, 0x1000, 0x1e6, 0x1e6),
        // `.boot.bss`: no bytes in the file.
        load(MIB + 0x1000, 0x2000, 0, 0x9008),
    ];
    for (paddr, offset, filesz, memsz) in
        [(0x10b000, 0x2000, 0x7000, 0x7000), (0x112000, 0x9000, 0x1000, 0x3000)]
    {
        loads.push(Load { vaddr: higher_half + paddr, ..load(paddr, offset, filesz, memsz) });
    }
    elf(MIB + 0x30, &loads, 0xa000)
}

#[test]
fn elf_plan_the_kernel() {
    let Some(path) = std::env::var_os("RADIX_KERNEL") else {
        eprintln!("elf_plan_the_kernel: RADIX_KERNEL is not set, so no built kernel is planned");
        return;
    };
    let bytes = std::fs::read(&path).unwrap();
    let plan = plan(&bytes).unwrap();
    let first = &plan.segments[0];
    assert!(first.paddr <= plan.entry && plan.entry < first.paddr + first.memsz);
    // linker.ld puts the kernel at 16 MiB.
    assert_eq!(plan.low, 16 << 20);
    assert_eq!(first.paddr, plan.low);
    assert!(plan.high > plan.low);
    for pair in plan.segments.windows(2) {
        assert!(pair[0].paddr + pair[0].memsz <= pair[1].paddr);
    }
    for segment in &plan.segments {
        assert!(segment.file.len() <= segment.memsz as usize);
        assert!(segment.file.end <= bytes.len());
    }
}

#[test]
fn elf_plans_by_physical_address() {
    let plan = plan(&kernel_shaped()).unwrap();
    assert_eq!(plan.entry, 0x10_0030);
    assert_eq!(plan.low, 0x10_0000);
    // The last segment's address plus its size in memory.
    assert_eq!(plan.high, 0x112000 + 0x3000);
    let addresses: Vec<u32> = plan.segments.iter().map(|segment| segment.paddr).collect();
    assert_eq!(addresses, [0x10_0000, 0x10_1000, 0x10b000, 0x112000]);
    assert_eq!(plan.segments[0], Segment { paddr: 0x10_0000, file: 0x1000..0x11e6, memsz: 0x1e6 });
    // No bytes in the file, and an empty range where the file has none.
    assert_eq!(plan.segments[1].file, 0x2000..0x2000);
    assert_eq!(plan.segments[3].memsz, 0x3000);
}

#[test]
fn elf_orders_segments_by_address_whatever_the_table_says() {
    let loads = [
        load(0x20_0000, 0x1000, 0x100, 0x100),
        load(0x10_0000, 0x2000, 0x100, 0x200),
        load(0x30_0000, 0x3000, 0, 0x1000),
    ];
    let plan = plan(&elf(0x10_0000, &loads, 0x4000)).unwrap();
    assert_eq!(
        plan.segments.iter().map(|s| s.paddr).collect::<Vec<_>>(),
        [0x10_0000, 0x20_0000, 0x30_0000]
    );
    // The first segment is the lowest, not the first in the table.
    assert_eq!(plan.low, 0x10_0000);
    assert_eq!(plan.high, 0x30_1000);
    assert_eq!(
        plan_error(&elf(0x20_0000, &loads, 0x4000)),
        ElfError::EntryOutsideFirstSegment(0x20_0000)
    );
}

fn plan_error(bytes: &[u8]) -> ElfError {
    plan(bytes).unwrap_err()
}

#[test]
fn elf_refusals() {
    let sound = load(MIB, 0x1000, 0x100, 0x100);
    let file = |loads: &[Load]| elf(MIB, loads, 0x4000);

    // A segment at 0x8_0000, below 1 MiB.
    let low = load(0x8_0000, 0x1000, 0x100, 0x100);
    assert_eq!(plan_error(&elf(0x8_0000, &[low], 0x4000)), ElfError::BelowOneMebibyte(0x8_0000));
    assert_eq!(plan_error(&file(&[sound, low])), ElfError::BelowOneMebibyte(0x8_0000));
    // Past 4 GiB: starting there, ending there, and ending a byte past the
    // last address a 32-bit end can say.
    for (paddr, memsz) in [(4 * GIB, 0x1000), (4 * GIB - 0x1000, 0x2000), (MIB, 4 * GIB - MIB + 1)]
    {
        let far = load(paddr, 0x1000, 0, memsz);
        assert_eq!(
            plan_error(&file(&[sound, far])),
            ElfError::PastFourGibibytes(paddr),
            "{paddr:#x}"
        );
    }
    assert_eq!(
        plan_error(&file(&[sound, load(u64::MAX - 8, 0x1000, 0, 0x100)])),
        ElfError::PastFourGibibytes(u64::MAX - 8)
    );
    // The last segment to end exactly below 4 GiB loads.
    assert!(plan(&file(&[sound, load(4 * GIB - 0x2000, 0x1000, 0, 0x1fff)])).is_ok());
    // Overlapping, by a byte and by being the same.
    let by_a_byte = load(MIB + 0xff, 0x2000, 0x10, 0x10);
    assert_eq!(
        plan_error(&file(&[sound, by_a_byte])),
        ElfError::Overlap(MIB as u32, MIB as u32 + 0xff)
    );
    assert_eq!(plan_error(&file(&[sound, sound])), ElfError::Overlap(MIB as u32, MIB as u32));
    assert!(plan(&file(&[sound, load(MIB + 0x100, 0x2000, 0x10, 0x10)])).is_ok());
    // More bytes in the file than in memory.
    let big_file = load(MIB, 0x1000, 0x101, 0x100);
    assert_eq!(plan_error(&file(&[big_file])), ElfError::FileLargerThanMemory(MIB as u32));
    // Entry outside the first segment: before it, after it, in the second.
    for entry in [MIB - 1, MIB + 0x100, 2 * MIB] {
        let loads = [sound, load(2 * MIB, 0x2000, 0x100, 0x100)];
        assert_eq!(
            plan_error(&elf(entry, &loads, 0x4000)),
            ElfError::EntryOutsideFirstSegment(entry)
        );
    }
    // More than 16 segments, and exactly 16.
    let many: Vec<Load> = (0..17).map(|n| load(MIB + n * 0x1000, 0x1000, 0, 0x1000)).collect();
    assert_eq!(plan_error(&file(&many)), ElfError::TooManySegments);
    assert_eq!(plan(&file(&many[..16])).unwrap().segments.len(), 16);
    // Nothing to load.
    assert_eq!(plan_error(&file(&[])), ElfError::NoSegments);
}

#[test]
fn elf_refuses_other_files() {
    let good = kernel_shaped();
    assert_eq!(plan_error(b""), ElfError::NotElf);
    assert_eq!(plan_error(b"MZ\x90\0"), ElfError::NotElf);
    // 32-bit, big-endian, and another machine.
    for (at, value) in [(4, 1u8), (5, 2), (18, 3), (18, 183)] {
        let mut bytes = good.clone();
        bytes[at] = value;
        assert_eq!(plan_error(&bytes), ElfError::NotElf64X86, "byte {at} = {value}");
    }
    assert_eq!(plan_error(&good[..40]), ElfError::Truncated("header"));
    // A table that is not there, a header size too small, a segment's bytes
    // past the end of the file.
    let mut bytes = good.clone();
    bytes[32..40].copy_from_slice(&0x10_0000u64.to_le_bytes());
    assert_eq!(plan_error(&bytes), ElfError::Truncated("program header table"));
    let mut bytes = good.clone();
    bytes[54..56].copy_from_slice(&40u16.to_le_bytes());
    assert_eq!(plan_error(&bytes), ElfError::Truncated("program header size"));
    assert_eq!(plan_error(&good[..0x9000]), ElfError::Truncated("segment"));
    let mut bytes = good;
    bytes[32..40].copy_from_slice(&u64::MAX.to_le_bytes());
    assert_eq!(plan_error(&bytes), ElfError::Truncated("program header table"));
}

#[test]
fn elf_damaged_input_gives_an_error_never_a_panic() {
    let good = kernel_shaped();
    for length in 0..good.len().min(0x400) {
        let _ = plan(&good[..length]);
    }
    for offset in 0..64 + 5 * 56 {
        for value in [0x00, 0xff, 0x80, 0x7f] {
            let mut bytes = good.clone();
            bytes[offset] = value;
            let _ = plan(&bytes);
        }
    }
}

#[test]
fn elf_passes_over_segments_with_no_bytes_in_memory() {
    // An empty header below 1 MiB, as a linker can leave one, changes
    // nothing: neither where the kernel goes nor which segment is first.
    let mut loads = vec![load(0, 0, 0, 0)];
    loads.push(load(MIB, 0x1000, 0x100, 0x200));
    let plan = plan(&elf(MIB + 0x10, &loads, 0x2000)).unwrap();
    assert_eq!(plan.segments.len(), 1);
    assert_eq!((plan.low, plan.high), (MIB as u32, (MIB + 0x200) as u32));
}
