// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The encryption of a plain root in place (ADR 0982), as the programs
//! around the kernel's part of it do it: the record it begins with, asking
//! for each step, and wiping what the root had in front.

use std::fs::File;
use std::io;
use std::ops::Range;

use luks::{Store, Volume, VolumeKey};
use radix_abi::{Status, block};
use radix_crypt::record::{BYTES, KEY, LEN, PLACES, Record, SHIFT};
use zeroize::Zeroizing;

use crate::control;

/// What the key that authenticates the record is derived from the volume's
/// key for.
pub const LABEL: &str = "dukovo: the record of an encryption in place";

/// Where a Btrfs has its superblock.
const SUPERBLOCK: u64 = 65_536;

/// Where the record's places end, and the header before them.
const HEADER_END: u64 = PLACES[1] + LEN as u64;

/// How far the encryption is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    /// The bytes still to carry.
    pub left: u64,
    /// All there were.
    pub all: u64,
}

/// The newer record on `store`, whose volume's key is `key`; `None` if
/// there is none, or none that the key authenticates.
///
/// # Errors
///
/// If the disk cannot be read.
pub fn record(store: &impl Store, key: &VolumeKey) -> io::Result<Option<Record>> {
    let key = key.derive(LABEL);
    let read = |place| {
        let mut block = [0; BYTES];
        store.read_at(&mut block, place)?;
        io::Result::Ok(Record::decode(&block, &key))
    };
    Ok(Record::newest(read(PLACES[0])?, read(PLACES[1])?))
}

/// The most bytes a root on a partition of `device` bytes may have to be
/// encrypted there, and what the record says it has then; 0 if the
/// partition is too small.
#[must_use]
pub fn room(device: u64) -> u64 {
    let size = device.saturating_sub(2 * SHIFT);
    size - size % radix_crypt::record::BLOCK
}

/// Writes the record an encryption begins with: a root of `size` bytes,
/// all of it plain and in place.
///
/// # Errors
///
/// `InvalidInput` if it is larger than [`room`] has it, or if the disk
/// fails.
pub fn begin(store: &impl Store, key: &VolumeKey, size: u64) -> io::Result<()> {
    let record = Record::first(size, store.len()?)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the root is too large"))?;
    let key: Zeroizing<[u8; KEY]> = key.derive(LABEL);
    let mut block = [0; LEN];
    block[..BYTES].copy_from_slice(&record.encode(&key));
    // The other place may hold anything, which this key did not
    // authenticate; but nothing of it is to be left.
    for place in PLACES {
        let block = if place == record.place() { &block } else { &[0; LEN] };
        store.write_at(block, place)?;
    }
    store.flush()
}

/// Has the kernel carry up to `most` bytes on the unlocked device
/// `unlocked`, and gives how far it is. With `most` 0 it only says.
///
/// # Errors
///
/// The kernel's status (radix-block(2)).
pub fn step(unlocked: &File, most: u64) -> Result<Progress, Status> {
    let mut value = [0; 16];
    value[..8].copy_from_slice(&most.to_le_bytes());
    control(unlocked, block::CONVERT, &mut value)?;
    let long = |at: usize| u64::from_le_bytes(std::array::from_fn(|i| value[at + i]));
    Ok(Progress { left: long(0), all: long(8) })
}

/// Whether the superblock of the plain root is still in front, and with it
/// the rest of what [`wipe_front`] wipes.
///
/// # Errors
///
/// If the disk fails.
pub fn has_front(store: &impl Store) -> io::Result<bool> {
    let mut magic = [0; 8];
    store.read_at(&mut magic, SUPERBLOCK + 64)?;
    Ok(&magic == b"_BHRfS_M")
}

/// Writes zeros over what the root had in front, once that has moved:
/// around the two copies of the header, the record and the keyslots. The
/// superblock goes last, so that [`has_front`] tells of a cut.
///
/// # Errors
///
/// If the disk fails.
pub fn wipe_front(store: &impl Store, volume: &Volume) -> io::Result<()> {
    let zeros = vec![0; 1 << 20];
    let gaps = gaps(&volume.areas());
    for gap in gaps.into_iter().rev() {
        if gap.contains(&SUPERBLOCK) {
            store.flush()?;
        }
        let mut at = gap.start;
        while at < gap.end {
            let len = (gap.end - at).min(zeros.len() as u64);
            store.write_at(&zeros[..len as usize], at)?;
            at += len;
        }
    }
    store.flush()
}

/// What of the first [`SHIFT`] bytes none of `areas`, which are in order,
/// nor the header and the record have.
fn gaps(areas: &[Range<u64>]) -> Vec<Range<u64>> {
    let mut gaps = Vec::new();
    let mut from = HEADER_END;
    for area in areas {
        if area.start > from {
            gaps.push(from..area.start.min(SHIFT));
        }
        from = from.max(area.end);
    }
    if from < SHIFT {
        gaps.push(from..SHIFT);
    }
    gaps
}

#[cfg(test)]
mod tests {
    use luks::{Hash, Kdf, KdfChoice, Memory, Options, Secret};
    use radix_crypt::record::Phase;

    use super::*;

    /// The header, the record and what is wiped keep clear of each other
    /// and of what the root still has in front.
    #[test]
    fn what_is_written_in_front_keeps_clear_of_the_rest() {
        const FRONT: Range<usize> = 65_536..65_536 + 4096;
        let store = Memory::from(vec![0xbb; 64 << 20]);
        store.write_at(b"_BHRfS_M", 65_536 + 64).unwrap();
        let before = store.bytes();
        let options = Options { in_place: true, ..Options::default() };
        let (mut volume, key) = Volume::create(&store, &options).unwrap();
        assert_eq!(record(&store, &key).unwrap(), None);
        begin(&store, &key, room(64 << 20)).unwrap();
        let fast = KdfChoice::Fixed(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 });
        volume.add_slot(&store, &key, Secret::Passphrase(b"one"), &fast).unwrap();
        let record = || record(&store, &key).unwrap().unwrap();
        assert_eq!((record().phase, record().size), (Phase::Whole, 32 << 20));
        let (after, front) = (store.bytes(), 1 << 20);
        assert!(after[FRONT] == before[FRONT] && after[front..] == before[front..]);

        assert!(has_front(&store).unwrap());
        wipe_front(&store, &volume).unwrap();
        assert!(!has_front(&store).unwrap());
        assert_eq!(record().phase, Phase::Whole);
        let read = Volume::read_any(&store).unwrap();
        assert!(!read.damaged());
        read.open(&store, Secret::Passphrase(b"one"), 1 << 20).unwrap();
        let (wiped, shift) = (store.bytes(), SHIFT as usize);
        assert!(wiped[shift..] == before[shift..]);
        // What is left are the headers, the record and the keyslots.
        let spared = volume.areas().iter().map(|area| area.end - area.start).sum::<u64>();
        let other = wiped[..shift].iter().filter(|byte| **byte != 0).count() as u64;
        assert!(other < HEADER_END + spared);
        assert!(wiped[FRONT].iter().all(|byte| *byte == 0));
        assert!(begin(&store, &key, room(64 << 20) + 4096).is_err());
    }

    #[test]
    fn gaps_are_what_nothing_has() {
        assert_eq!(gaps(&[]), vec![HEADER_END..SHIFT]);
        let (a, b) = (HEADER_END + 4096..HEADER_END + 8192, SHIFT - 8192..SHIFT);
        assert_eq!(gaps(&[a.clone(), b.clone()]), [HEADER_END..a.start, a.end..b.start]);
        // Keyslots that touch, lie on each other or pass the end.
        let all = HEADER_END..SHIFT + 4096;
        assert!(gaps(std::slice::from_ref(&all)).is_empty());
        assert_eq!(gaps(&[a.clone(), a.clone()]), [HEADER_END..a.start, a.end..SHIFT]);
    }

    #[test]
    fn a_root_that_just_fits_is_the_largest() {
        let device = (1 << 30) + 512;
        let size = room(device);
        assert!(Record::first(size, device).is_some());
        assert!(Record::first(size + 4096, device).is_none());
        assert_eq!(room(1 << 20), 0);
    }
}
