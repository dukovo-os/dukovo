// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Swap of a system whose root is encrypted (ADR 0978): the partition is
//! opened with a key that nobody knows and that goes with the start, so that
//! no memory is on the disk in the clear, and an empty swap area is made on
//! the unlocked device. Spark does so as it starts and swapon(8) later, and
//! both make the same of it.
//!
//! The partition's own header before [`START`] stays, which says what the
//! partition is for and keeps its name and UUID.

use alloc::vec;
use alloc::vec::Vec;

use radix_abi::block;

/// A page, the only size of page a swap area is made for, and the unit the
/// area is encrypted in.
pub const PAGE: usize = 4096;

/// What ends a swap area's first page.
pub const MAGIC: &[u8; 10] = b"SWAPSPACE2";

/// Where the encrypted area starts on its partition.
const START: u64 = 1 << 20;

/// What makes an encrypted swap area of a partition.
#[derive(Debug)]
pub struct Encrypted {
    /// The argument of `OPEN_ENCRYPTED` (radix-block(2)) on the partition.
    pub request: Vec<u8>,
    /// The first page of the unlocked device, as mkswap(8) writes it.
    pub header: Vec<u8>,
}

/// For a partition of `sectors` sectors of 512 bytes and the random `key`;
/// `None` if it is too small for an area.
#[must_use]
pub fn encrypted(sectors: u64, key: &[u8; 64]) -> Option<Encrypted> {
    let room = sectors.saturating_mul(512).saturating_sub(START);
    let length = room - room % PAGE as u64;
    let last_page = u32::try_from(length / PAGE as u64).unwrap_or(u32::MAX).saturating_sub(1);
    if last_page == 0 {
        return None;
    }
    let mut request = Vec::with_capacity(block::OPEN_ENCRYPTED_SIZE as usize);
    for word in [block::CIPHER_AES_XTS, block::UNLOCK_DISCARDS] {
        request.extend_from_slice(&word.to_le_bytes());
    }
    // Where it starts, how long it is, and its first unit's number.
    for word in [START, length, 0] {
        request.extend_from_slice(&word.to_le_bytes());
    }
    // The unit's size and the key's.
    for word in [PAGE as u32, 64] {
        request.extend_from_slice(&word.to_le_bytes());
    }
    request.extend_from_slice(key);
    // Version 1, the last page, and no bad pages.
    let mut header = vec![0u8; PAGE];
    header[1024..1028].copy_from_slice(&1u32.to_le_bytes());
    header[1028..1032].copy_from_slice(&last_page.to_le_bytes());
    header[PAGE - MAGIC.len()..].copy_from_slice(MAGIC);
    Some(Encrypted { request, header })
}

#[cfg(test)]
mod tests {
    use radix_abi::block;

    use super::{MAGIC, PAGE, START, encrypted};

    #[test]
    fn the_area_starts_after_the_partition_s_own_header_and_ends_in_it() {
        let sectors = (START + 10 * PAGE as u64 + 512) / 512;
        let area = encrypted(sectors, &[7; 64]).unwrap();
        assert_eq!(area.request.len(), block::OPEN_ENCRYPTED_SIZE as usize);
        let long = |at: usize| u64::from_le_bytes(area.request[at..at + 8].try_into().unwrap());
        // The page that is not whole at the end is left out.
        assert_eq!((long(8), long(16)), (START, 10 * PAGE as u64));
        assert_eq!(&area.request[40..], &[7; 64]);
        assert_eq!(area.header[1028..1032], 9u32.to_le_bytes());
        assert_eq!(&area.header[PAGE - MAGIC.len()..], MAGIC);
    }

    #[test]
    fn a_partition_with_room_for_one_page_or_none_makes_no_area() {
        for sectors in [0, START / 512, (START + PAGE as u64) / 512] {
            assert!(encrypted(sectors, &[0; 64]).is_none(), "{sectors}");
        }
    }
}
