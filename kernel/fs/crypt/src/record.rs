// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How far the encryption of a filesystem in place has come (ADR 0982),
//! as a record on the disk says it: written by the kernel after each step,
//! read by it when the volume is opened and by the programs that start and
//! finish it (encrypt(8)).
//!
//! The filesystem was made smaller by twice [`SHIFT`] first. Its content,
//! [`Record::size`] bytes, moves up by `SHIFT`, which makes room for the
//! LUKS header in front of it, and is encrypted as it moves:
//!
//! ```text
//!             0        SHIFT          boundary                 size        end
//! whole       | header, and the filesystem around it           | free      |
//! moving      | header | plain        | free   | encrypted, moved up | front |
//! home        | header | encrypted, all of it moved up                | free |
//! ```
//!
//! The first `SHIFT` bytes cannot move to their place before the plain
//! bytes there have gone, so they are encrypted into the last `SHIFT`
//! bytes of the device, the *front*, until the end. From then on nothing
//! but the volume's key opens the filesystem, and no other system takes
//! the disk for a plain one.

use hmac::{Hmac, Mac as _};
use sha2::Sha256;

/// How far the content moves up, and the length of the LUKS header: 16 MiB.
#[cfg(not(test))]
pub const SHIFT: u64 = 16 << 20;
/// A sixteenth of it, for this crate's own tests, which convert a disk some
/// thousand times.
#[cfg(test)]
pub const SHIFT: u64 = 1 << 20;

/// The bytes of a record, which is a whole block of any disk.
pub const LEN: usize = 4096;

/// The two places of the record on the device, written in turn so that one
/// is always whole: after the two copies of the LUKS2 header's text, and
/// before byte 65,536, where a Btrfs has its superblock. Neither the
/// filesystem nor the keyslots have anything there.
pub const PLACES: [u64; 2] = [32_768, 32_768 + LEN as u64];

/// The bytes of the key that authenticates it, which programs derive from
/// the volume's key.
pub const KEY: usize = 32;

/// What everything moves in whole multiples of: the volume's unit.
pub const BLOCK: u64 = 4096;

const MAGIC: &[u8; 8] = b"DKVOMOVE";
const VERSION: u32 = 1;

/// Where the record's fields end and its authentication begins.
const FIELDS: usize = 48;
/// The bytes of a record that are not zeros.
pub const BYTES: usize = FIELDS + 32;

/// What of the filesystem is where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// All of it is plain and in place: nothing was begun, and the header
    /// can go again.
    Whole,
    /// Its first [`SHIFT`] bytes are encrypted at the device's end, what
    /// lies below the boundary is plain and in place, and the rest is
    /// encrypted and moved up.
    Moving,
    /// All of it is encrypted and moved up.
    Home,
}

/// A record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    /// Which write it is; the higher of two is the newer.
    pub sequence: u64,
    /// What is where.
    pub phase: Phase,
    /// Where what was moved begins, in bytes of the filesystem: from
    /// `size` down to [`SHIFT`].
    pub boundary: u64,
    /// The filesystem's length in bytes.
    pub size: u64,
}

impl Record {
    /// The first record of a filesystem `size` bytes long, on a device of
    /// `device` bytes; `None` if it does not fit there.
    #[must_use]
    pub fn first(size: u64, device: u64) -> Option<Record> {
        let record = Record { sequence: 1, phase: Phase::Whole, boundary: size, size };
        (record.fits(device) && record.is_sound()).then_some(record)
    }

    /// Whether the filesystem, moved up, and the front after it fit on a
    /// device of `device` bytes.
    #[must_use]
    pub fn fits(&self, device: u64) -> bool {
        self.size.checked_add(2 * SHIFT).is_some_and(|end| end <= device)
    }

    fn is_sound(&self) -> bool {
        self.size > SHIFT
            && self.size.is_multiple_of(BLOCK)
            && self.boundary.is_multiple_of(BLOCK)
            && (SHIFT..=self.size).contains(&self.boundary)
            && (self.phase != Phase::Home || self.boundary == SHIFT)
    }

    /// Which of [`PLACES`] it is written at.
    #[must_use]
    pub fn place(&self) -> u64 {
        PLACES[(self.sequence % 2) as usize]
    }

    /// The bytes the steps from the first to the last carry: the front
    /// twice.
    #[must_use]
    pub fn work(&self) -> u64 {
        self.size + SHIFT
    }

    /// Those of them left to carry.
    #[must_use]
    pub fn left(&self) -> u64 {
        match self.phase {
            Phase::Whole => self.work(),
            Phase::Moving => self.boundary,
            Phase::Home => 0,
        }
    }

    /// The start of its block, authenticated with `key`; zeros follow.
    #[must_use]
    pub fn encode(&self, key: &[u8; KEY]) -> [u8; BYTES] {
        let mut block = [0; BYTES];
        let phase: u32 = match self.phase {
            Phase::Whole => 0,
            Phase::Moving => 1,
            Phase::Home => 2,
        };
        block[..8].copy_from_slice(MAGIC);
        block[8..12].copy_from_slice(&VERSION.to_le_bytes());
        block[12..16].copy_from_slice(&phase.to_le_bytes());
        for (at, value) in [(16, self.sequence), (24, self.boundary), (32, self.size), (40, SHIFT)]
        {
            block[at..at + 8].copy_from_slice(&value.to_le_bytes());
        }
        let mac = mac(&block[..FIELDS], key).finalize().into_bytes();
        block[FIELDS..].copy_from_slice(&mac);
        block
    }

    /// Reads the record in `block`; `None` if there is none, or `key` did
    /// not authenticate it. Without that, whoever has the disk for a while
    /// could say that a finished volume is half plain, and have what is
    /// written to it from then on in the clear (as CVE-2021-4122 had it
    /// for Linux's).
    #[must_use]
    pub fn decode(block: &[u8], key: &[u8; KEY]) -> Option<Record> {
        let block = block.first_chunk::<BYTES>()?;
        let long =
            |at: usize| block[at..].first_chunk().map_or(0, |bytes| u64::from_le_bytes(*bytes));
        let code = (long(8) >> 32) as u32;
        if &block[..8] != MAGIC || long(8) as u32 != VERSION || long(40) != SHIFT {
            return None;
        }
        mac(&block[..FIELDS], key).verify_slice(&block[FIELDS..]).ok()?;
        let phase = match code {
            0 => Phase::Whole,
            1 => Phase::Moving,
            2 => Phase::Home,
            _ => return None,
        };
        let record = Record { sequence: long(16), phase, boundary: long(24), size: long(32) };
        record.is_sound().then_some(record)
    }

    /// The newer of the two places' records.
    #[must_use]
    pub fn newest(first: Option<Record>, second: Option<Record>) -> Option<Record> {
        match (first, second) {
            (Some(a), Some(b)) => Some(if a.sequence >= b.sequence { a } else { b }),
            (a, b) => a.or(b),
        }
    }
}

fn mac(fields: &[u8], key: &[u8; KEY]) -> Hmac<Sha256> {
    // HMAC's own padding of a key shorter than its block of 64 bytes.
    let mut padded = [0; 64];
    padded[..KEY].copy_from_slice(key);
    let mut mac = Hmac::<Sha256>::new(&padded.into());
    mac.update(fields);
    mac
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICE: u64 = 1 << 30;
    const KEY_A: [u8; KEY] = [7; KEY];

    fn block(record: Record) -> [u8; BYTES] {
        record.encode(&KEY_A)
    }

    #[test]
    fn what_is_written_reads_back() {
        let first = Record::first(DEVICE - 2 * SHIFT, DEVICE).unwrap();
        assert_eq!(first.left(), first.work());
        for record in [
            first,
            Record { sequence: 9, phase: Phase::Moving, boundary: SHIFT + 8192, ..first },
            Record { sequence: u64::MAX, phase: Phase::Home, boundary: SHIFT, ..first },
        ] {
            assert_eq!(Record::decode(&block(record), &KEY_A), Some(record));
        }
    }

    #[test]
    fn a_record_that_was_changed_is_refused() {
        let good = block(Record::first(DEVICE - 2 * SHIFT, DEVICE).unwrap());
        assert_eq!(Record::decode(&good, &[8; KEY]), None);
        for at in 0..BYTES {
            let mut bad = good;
            bad[at] ^= 1;
            assert_eq!(Record::decode(&bad, &KEY_A), None, "byte {at}");
        }
    }

    /// A record whose numbers make no sense is refused even when it
    /// authenticates.
    #[test]
    fn a_record_that_does_not_add_up_is_refused() {
        let fine = Record::first(DEVICE - 2 * SHIFT, DEVICE).unwrap();
        for bad in [
            Record { boundary: fine.size + BLOCK, ..fine },
            Record { boundary: SHIFT - BLOCK, ..fine },
            Record { boundary: SHIFT + 512, ..fine },
            Record { size: fine.size + 512, ..fine },
            Record { size: SHIFT, boundary: SHIFT, ..fine },
            Record { phase: Phase::Home, ..fine },
        ] {
            assert_eq!(Record::decode(&block(bad), &KEY_A), None, "{bad:?}");
        }
        assert_eq!(Record::first(DEVICE - 2 * SHIFT + BLOCK, DEVICE), None);
        assert!(!Record { size: u64::MAX - 4095, ..fine }.fits(DEVICE));
    }

    #[test]
    fn the_newer_record_counts() {
        let a = Record::first(DEVICE - 2 * SHIFT, DEVICE).unwrap();
        let b = Record { sequence: 2, phase: Phase::Moving, ..a };
        assert_ne!(a.place(), b.place());
        assert_eq!(Record::newest(Some(a), Some(b)), Some(b));
        assert_eq!(Record::newest(Some(b), Some(a)), Some(b));
        assert_eq!(Record::newest(None, Some(a)), Some(a));
        assert_eq!(Record::newest(None, None), None);
    }
}
