// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Directory entries: which one names the file being looked for.
//!
//! A directory is a run of 32-byte entries. A file has a short entry with
//! its 8.3 name, and when its name needs more it has long-name entries
//! before that, each holding 13 UTF-16 units, the last part of the name
//! first. A long name belongs to the short entry that follows it only when
//! the entries count down to 1 without a gap and carry the checksum of
//! that short entry's name (Microsoft's specification, "Long Directory
//! Entry"); a long name that fails either test was left behind by a
//! program that knows no long names, and is ignored.
//!
//! Names are compared without regard to ASCII case and exactly otherwise,
//! as the specification's case-insensitive match is for the ASCII
//! letters, and Unicode folding needs tables a boot program does not carry.

use core::ops::ControlFlow;

use crate::layout::FatKind;

/// The size of a directory entry.
pub(crate) const ENTRY_BYTES: usize = 32;

/// The first byte of an entry that ends the directory: nothing follows.
const END_OF_DIRECTORY: u8 = 0x00;
/// The first byte of a deleted entry.
const DELETED: u8 = 0xE5;
const ATTR_VOLUME_LABEL: u8 = 0x08;
const ATTR_DIRECTORY: u8 = 0x10;
/// The attribute bits (read-only, hidden, system, volume label) that mark
/// a long-name entry, and the mask that reads them.
const ATTR_LONG_NAME: u8 = 0x0F;
const ATTR_LONG_NAME_MASK: u8 = 0x3F;
/// The bit of a long-name entry's first byte that marks the last part of
/// the name, which comes first in the directory.
const LAST_PART: u8 = 0x40;
/// A long name has at most 20 parts of 13 units (255 units in all).
const MAX_PARTS: u8 = 20;
const UNITS_PER_PART: usize = 13;
/// Where in a long-name entry its 13 units are.
const UNIT_AT: [usize; UNITS_PER_PART] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];

/// What a matching directory entry says about its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) first_cluster: u32,
    pub(crate) size: u32,
    pub(crate) is_directory: bool,
}

/// The long name being gathered from the entries just read.
struct LongName {
    units: [u16; MAX_PARTS as usize * UNITS_PER_PART],
    /// How many units the name has room for, from its first entry.
    length: usize,
    /// The number the next entry must carry; 0 when none is expected.
    next_part: u8,
    /// The checksum every entry of the name carries.
    checksum: u8,
    /// Whether the entries came down to part 1 in order.
    whole: bool,
}

impl LongName {
    fn reset(&mut self) {
        self.length = 0;
        self.next_part = 0;
        self.whole = false;
    }

    /// Takes a long-name entry.
    fn push(&mut self, raw: &[u8; ENTRY_BYTES]) {
        let part = raw[0] & 0x1F;
        if raw[0] & LAST_PART != 0 {
            self.reset();
            if !(1..=MAX_PARTS).contains(&part) {
                return;
            }
            self.checksum = raw[13];
            self.length = usize::from(part) * UNITS_PER_PART;
        } else if self.next_part == 0 || part != self.next_part || raw[13] != self.checksum {
            self.reset();
            return;
        }
        let first = (usize::from(part) - 1) * UNITS_PER_PART;
        for (slot, at) in self.units[first..first + UNITS_PER_PART].iter_mut().zip(UNIT_AT) {
            *slot = u16::from_le_bytes([raw[at], raw[at + 1]]);
        }
        self.next_part = part - 1;
        self.whole = part == 1;
    }

    /// Whether the name gathered belongs to the short entry whose name has
    /// checksum `short_name_checksum`, and spells `wanted`.
    fn spells(&self, short_name_checksum: u8, wanted: &str) -> bool {
        if !self.whole || self.checksum != short_name_checksum {
            return false;
        }
        // A name ends at its first zero unit, and the unused rest of its
        // last part is filled with 0xFFFF.
        let units = &self.units[..self.length];
        let end = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
        same_name(&units[..end], wanted)
    }
}

/// The checksum a short name's long-name entries carry (the specification's
/// `ChkSum`), over the 11 bytes of the name and its extension.
fn short_name_checksum(name: &[u8]) -> u8 {
    name.iter().fold(0u8, |sum, &byte| sum.rotate_right(1).wrapping_add(byte))
}

/// Whether `units` spell `wanted`, ASCII letters in either case.
pub(crate) fn same_name(units: &[u16], wanted: &str) -> bool {
    let fold = |unit: u16| match u8::try_from(unit) {
        Ok(byte) => u16::from(byte.to_ascii_uppercase()),
        Err(_) => unit,
    };
    let mut wanted = wanted.encode_utf16();
    for &unit in units {
        match wanted.next() {
            Some(other) if fold(unit) == fold(other) => {}
            _ => return false,
        }
    }
    wanted.next().is_none()
}

/// Whether the entry's 8.3 name is `wanted`, ASCII letters in either case.
///
/// The name is in the volume's OEM code page, which this crate does not
/// know, so a byte above 0x7F matches only if `wanted`'s UTF-8 has it:
/// names with other letters are found by their long names.
fn short_name_is(raw: &[u8; ENTRY_BYTES], wanted: &str) -> bool {
    let mut name = [0u8; 12];
    let mut length = 0;
    let (base, extension) = raw[..11].split_at(8);
    for (index, part) in [base, extension].into_iter().enumerate() {
        if index == 1 && part[0] != b' ' {
            name[length] = b'.';
            length += 1;
        }
        for &byte in part.iter().take_while(|&&byte| byte != b' ') {
            name[length] = byte;
            length += 1;
        }
    }
    name[..length].eq_ignore_ascii_case(wanted.as_bytes())
}

/// Looks through a directory's entries, one after another, for one name.
pub(crate) struct Matcher<'a> {
    wanted: &'a str,
    long_name: LongName,
}

impl<'a> Matcher<'a> {
    /// A matcher for the entry named `wanted`.
    pub(crate) fn new(wanted: &'a str) -> Matcher<'a> {
        Matcher {
            wanted,
            long_name: LongName {
                units: [0; MAX_PARTS as usize * UNITS_PER_PART],
                length: 0,
                next_part: 0,
                checksum: 0,
                whole: false,
            },
        }
    }

    /// Takes the next entry of the directory. `Break(Some(found))` means
    /// it names the file; `Break(None)` that the directory ends here;
    /// `Continue` that the search goes on. A long-name entry may be
    /// followed by its short entry in the next sector or cluster, so one
    /// matcher serves the whole directory.
    pub(crate) fn entry(
        &mut self,
        raw: &[u8; ENTRY_BYTES],
        kind: FatKind,
    ) -> ControlFlow<Option<Found>> {
        match raw[0] {
            END_OF_DIRECTORY => return ControlFlow::Break(None),
            DELETED => {
                self.long_name.reset();
                return ControlFlow::Continue(());
            }
            _ => {}
        }
        let attributes = raw[11];
        if attributes & ATTR_LONG_NAME_MASK == ATTR_LONG_NAME {
            self.long_name.push(raw);
            return ControlFlow::Continue(());
        }
        // The entries of a directory's own "." and "..", and the volume's
        // label, name no file.
        let names_a_file = attributes & ATTR_VOLUME_LABEL == 0 && raw[0] != b'.';
        let is_wanted = names_a_file
            && (short_name_is(raw, self.wanted)
                || self.long_name.spells(short_name_checksum(&raw[..11]), self.wanted));
        self.long_name.reset();
        if !is_wanted {
            return ControlFlow::Continue(());
        }
        let low = u32::from(u16::from_le_bytes([raw[26], raw[27]]));
        // FAT12 and FAT16 entries have the high half of the cluster number
        // reserved, and some old systems keep other things there.
        let high = match kind {
            FatKind::Fat32 => u32::from(u16::from_le_bytes([raw[20], raw[21]])),
            FatKind::Fat12 | FatKind::Fat16 => 0,
        };
        ControlFlow::Break(Some(Found {
            first_cluster: (high << 16) | low,
            size: u32::from_le_bytes([raw[28], raw[29], raw[30], raw[31]]),
            is_directory: attributes & ATTR_DIRECTORY != 0,
        }))
    }
}
