// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kernel's load plan, from its ELF file (ADR 0961).
//!
//! The stub reads the kernel file into memory and asks [`plan`] where each
//! loadable segment goes and how much room the kernel needs. The kernel is
//! linked in the top 2 GiB of the address space with `AT()` load addresses
//! (`kernel/arch/x86_64/linker.ld`), so a segment's `p_vaddr` and `p_paddr`
//! differ: the plan is made from `p_paddr` alone, the addresses Multiboot2
//! promises the kernel is loaded at, and the kernel's own boot code maps the
//! rest. The kernel's entry is a 32-bit function in the first segment.
//!
//! [`crate::memory`] checks the range the plan names against the firmware's
//! memory map, and the hand-off in `efiapi` copies the segments. A kernel that
//! is refused here was linked wrongly: read `readelf -lW` of it against the
//! refusals below. The test `elf_plan_the_kernel` plans a built kernel.

use alloc::vec::Vec;
use core::fmt;
use core::ops::Range;

use crate::le::{u16_at, u32_at, u64_at};

/// The lowest address a segment may load at: below it are the real-mode
/// areas and the firmware's.
pub const LOWEST_ADDRESS: u32 = 1 << 20;

/// Most `PT_LOAD` segments a kernel may have.
pub const MAX_SEGMENTS: usize = 16;

const PT_LOAD: u32 = 1;
const EM_X86_64: u16 = 62;
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const PROGRAM_HEADER_SIZE: usize = 56;

/// One `PT_LOAD` segment: where its bytes are in the file, and where they go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// Physical address the segment loads at.
    pub paddr: u32,
    /// The segment's bytes in the file.
    pub file: Range<usize>,
    /// The segment's size in memory; the bytes after the file's are zeros.
    pub memsz: u32,
}

/// Where a kernel's segments go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The kernel's entry, a physical address in the first segment.
    pub entry: u32,
    /// The segments, by ascending address; none overlaps another.
    pub segments: Vec<Segment>,
    /// The lowest address any segment uses.
    pub low: u32,
    /// The address after the last byte any segment uses.
    pub high: u32,
}

/// Why a kernel's ELF file was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ElfError {
    /// The file does not begin with `\x7fELF`.
    NotElf,
    /// An ELF file, but not a little-endian 64-bit one for x86-64.
    NotElf64X86,
    /// A table or a segment's bytes lie outside the file. The text says which.
    Truncated(&'static str),
    /// No `PT_LOAD` segment.
    NoSegments,
    /// More than [`MAX_SEGMENTS`] `PT_LOAD` segments.
    TooManySegments,
    /// A segment loads below [`LOWEST_ADDRESS`], at this address.
    BelowOneMebibyte(u64),
    /// A segment at this address ends past 4 GiB; the last address a segment
    /// may use is `0xffff_fffe`, so that the end fits 32 bits.
    PastFourGibibytes(u64),
    /// Two segments, at these addresses, share memory.
    Overlap(u32, u32),
    /// The segment at this address has more bytes in the file than in
    /// memory.
    FileLargerThanMemory(u32),
    /// The entry, this address, is not in the first segment.
    EntryOutsideFirstSegment(u64),
}

impl fmt::Display for ElfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ElfError::NotElf => f.write_str("the kernel is not an ELF file"),
            ElfError::NotElf64X86 => {
                f.write_str("the kernel is not a little-endian 64-bit ELF file for x86-64")
            }
            ElfError::Truncated(what) => write!(f, "the kernel's {what} lies outside its file"),
            ElfError::NoSegments => f.write_str("the kernel has no loadable segment"),
            ElfError::TooManySegments => {
                write!(f, "the kernel has more than {MAX_SEGMENTS} loadable segments")
            }
            ElfError::BelowOneMebibyte(paddr) => {
                write!(f, "a segment of the kernel loads at {paddr:#x}, below 1 MiB")
            }
            ElfError::PastFourGibibytes(paddr) => {
                write!(f, "the segment of the kernel at {paddr:#x} ends past 4 GiB")
            }
            ElfError::Overlap(first, second) => {
                write!(f, "the kernel's segments at {first:#x} and {second:#x} overlap")
            }
            ElfError::FileLargerThanMemory(paddr) => {
                write!(
                    f,
                    "the kernel's segment at {paddr:#x} has more bytes in its file than in memory"
                )
            }
            ElfError::EntryOutsideFirstSegment(entry) => {
                write!(f, "the kernel's entry {entry:#x} is not in its first segment")
            }
        }
    }
}

impl core::error::Error for ElfError {}

/// Plans the load of the kernel whose ELF file is `bytes`.
///
/// # Errors
///
/// `PT_LOAD` headers whose size in memory is 0 are passed over.
///
/// [`ElfError`] when `bytes` is not a 64-bit x86-64 ELF file, a table or a
/// segment's bytes lie outside it, or its segments cannot be loaded as they
/// are: a segment below 1 MiB or ending past 4 GiB, overlapping segments,
/// a segment with more bytes in the file than in memory, more than 16
/// segments, or an entry outside the first.
pub fn plan(bytes: &[u8]) -> Result<Plan, ElfError> {
    if !bytes.starts_with(b"\x7fELF") {
        return Err(ElfError::NotElf);
    }
    let (class, data) = (bytes.get(4), bytes.get(5));
    if class != Some(&ELFCLASS64)
        || data != Some(&ELFDATA2LSB)
        || u16_at(bytes, 18) != Some(EM_X86_64)
    {
        return Err(ElfError::NotElf64X86);
    }
    let truncated = ElfError::Truncated("header");
    let entry = u64_at(bytes, 24).ok_or(truncated.clone())?;
    let table = u64_at(bytes, 32).ok_or(truncated.clone())?;
    let entry_size = usize::from(u16_at(bytes, 54).ok_or(truncated.clone())?);
    let count = usize::from(u16_at(bytes, 56).ok_or(truncated)?);
    if entry_size < PROGRAM_HEADER_SIZE {
        return Err(ElfError::Truncated("program header size"));
    }
    let mut segments = Vec::new();
    for index in 0..count {
        let header = usize::try_from(table)
            .ok()
            .and_then(|table| table.checked_add(index * entry_size))
            .and_then(|start| bytes.get(start..start.checked_add(PROGRAM_HEADER_SIZE)?))
            .ok_or(ElfError::Truncated("program header table"))?;
        // A segment of no bytes in memory loads nothing, wherever it says;
        // linkers leave such headers behind.
        if u32_at(header, 0) == Some(PT_LOAD) && u64_at(header, 40) != Some(0) {
            if segments.len() == MAX_SEGMENTS {
                return Err(ElfError::TooManySegments);
            }
            segments.push(segment(header, bytes.len())?);
        }
    }
    segments.sort_by_key(|segment| segment.paddr);
    let Some(first) = segments.first() else {
        return Err(ElfError::NoSegments);
    };
    let (low, first_end) = (first.paddr, u64::from(first.paddr) + u64::from(first.memsz));
    for pair in segments.windows(2) {
        if u64::from(pair[0].paddr) + u64::from(pair[0].memsz) > u64::from(pair[1].paddr) {
            return Err(ElfError::Overlap(pair[0].paddr, pair[1].paddr));
        }
    }
    if entry < u64::from(low) || entry >= first_end {
        return Err(ElfError::EntryOutsideFirstSegment(entry));
    }
    // No end is past 4 GiB (`segment` checks), so the sums fit.
    let high = segments.iter().map(|segment| segment.paddr + segment.memsz).fold(low, u32::max);
    // The entry is inside the first segment, so it is below 4 GiB too.
    Ok(Plan { entry: entry as u32, segments, low, high })
}

/// The segment a `PT_LOAD` program header says, which must be whole in a file
/// of `file_len` bytes.
fn segment(header: &[u8], file_len: usize) -> Result<Segment, ElfError> {
    // `plan` gives a whole header, which has all of these fields.
    let (Some(offset), Some(paddr), Some(filesz), Some(memsz)) =
        (u64_at(header, 8), u64_at(header, 24), u64_at(header, 32), u64_at(header, 40))
    else {
        return Err(ElfError::Truncated("program header"));
    };
    if paddr < u64::from(LOWEST_ADDRESS) {
        return Err(ElfError::BelowOneMebibyte(paddr));
    }
    let end = paddr.checked_add(memsz).filter(|&end| end <= u64::from(u32::MAX));
    let (Some(paddr), Some(memsz), Some(_)) =
        (u32::try_from(paddr).ok(), u32::try_from(memsz).ok(), end)
    else {
        return Err(ElfError::PastFourGibibytes(paddr));
    };
    if filesz > u64::from(memsz) {
        return Err(ElfError::FileLargerThanMemory(paddr));
    }
    let file = usize::try_from(offset)
        .ok()
        .and_then(|start| Some(start..start.checked_add(usize::try_from(filesz).ok()?)?))
        .filter(|file| file.end <= file_len)
        .ok_or(ElfError::Truncated("segment"))?;
    Ok(Segment { paddr, file, memsz })
}

#[cfg(test)]
mod tests;
