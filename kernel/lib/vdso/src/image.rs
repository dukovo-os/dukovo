// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the vDSO's image says of itself (ADR 0955): its build ID and its
//! entry table, read from its notes. The crate and its build script share
//! this file, so the image is checked by the same code the kernel reads
//! it with.
//!
//! The entry table sits at [`TABLE_OFFSET`] of every build, and holds an
//! entry of [`ENTRY_SIZE`] bytes for each function: a jump to it, then
//! int3 padding. Every exported name is an entry, and an entry's function
//! never changes from build to build; new entries only go at the end. So a
//! program restored onto another build of the vDSO, which kept the
//! address of a function, still calls that function, as long as the
//! table is as long as the one it had. The note of type
//! [`NT_DUKOVO_TABLE`], named `Dukovo`, gives the version of these rules
//! ([`TABLE_VERSION`]) and how many entries the table has.

/// Where the entry table starts in the image, which `vdso.lds` puts it at.
pub const TABLE_OFFSET: u64 = 0x800;

/// The size of an entry of the table.
pub const ENTRY_SIZE: u64 = 16;

/// The version of the table's rules this code reads: the note says it,
/// and the version node `DUKOVO_2` of the image's symbols names it.
pub const TABLE_VERSION: u32 = 2;

/// The type of the GNU note that holds the build ID.
const NT_GNU_BUILD_ID: u32 = 3;

/// The type of the note, named `Dukovo`, that describes the entry table.
pub const NT_DUKOVO_TABLE: u32 = 1;

/// The ELF program header type of notes.
const PT_NOTE: u32 = 4;

/// The description of the note of type `kind` named `name` in a note
/// segment of `image`, an ELF file of 64 bits, little-endian: `None` if
/// there is none, or the file is not well formed where it is looked at.
#[must_use]
pub fn note<'a>(image: &'a [u8], name: &[u8], kind: u32) -> Option<&'a [u8]> {
    let phoff = usize::try_from(u64_at(image, 32)?).ok()?;
    let phnum = usize::from(u16::from_le_bytes(image.get(56..58)?.try_into().ok()?));
    for index in 0..phnum {
        let at = phoff.checked_add(index.checked_mul(56)?)?;
        if u32_at(image, at)? != PT_NOTE {
            continue;
        }
        let offset = usize::try_from(u64_at(image, at.checked_add(8)?)?).ok()?;
        let size = usize::try_from(u64_at(image, at.checked_add(32)?)?).ok()?;
        let mut notes = image.get(offset..offset.checked_add(size)?)?;
        while notes.len() >= 12 {
            let name_end = 12usize.checked_add(u32_at(notes, 0)? as usize)?;
            let desc_at = name_end.checked_next_multiple_of(4)?;
            let desc_end = desc_at.checked_add(u32_at(notes, 4)? as usize)?;
            let found = notes.get(12..name_end)?;
            let desc = notes.get(desc_at..desc_end)?;
            if u32_at(notes, 8)? == kind && found.strip_suffix(&[0]) == Some(name) {
                return Some(desc);
            }
            notes = notes.get(desc_end.checked_next_multiple_of(4)?..).unwrap_or_default();
        }
    }
    None
}

/// The build ID of `image`, which differs between any two builds that
/// differ at all: `None` if it has none.
#[must_use]
pub fn build_id(image: &[u8]) -> Option<&[u8]> {
    note(image, b"GNU", NT_GNU_BUILD_ID)
}

/// How many entries the entry table of `image` has: `None` if it has no
/// table, or one of rules other than [`TABLE_VERSION`].
#[must_use]
pub fn entries(image: &[u8]) -> Option<u32> {
    let desc = note(image, b"Dukovo", NT_DUKOVO_TABLE)?;
    (u32_at(desc, 0)? == TABLE_VERSION).then(|| u32_at(desc, 4)).flatten()
}

/// Whether byte `offset` of an image whose table has `entries` entries
/// is in the table: a thread stopped there, about to jump to a function,
/// may go on in another build.
#[must_use]
pub const fn in_table(offset: u64, entries: u32) -> bool {
    offset >= TABLE_OFFSET && offset - TABLE_OFFSET < entries as u64 * ENTRY_SIZE
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at.checked_add(8)?)?.try_into().ok()?))
}
