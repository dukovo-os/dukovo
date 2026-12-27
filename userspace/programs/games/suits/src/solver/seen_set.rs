// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The positions a search has met, each held as 128 bits of its written
//! form. The hash is our own, so a search goes the same way on every
//! computer and in every release. Two positions of one deal that share their
//! 128 bits are rarer than a broken memory.

/// A set of positions that holds up to the number it is made for.
pub(super) struct SeenSet {
    /// Open addressing with linear probing; 0 is a free slot.
    slots: Vec<u128>,
    len: u32,
}

/// The finishing mix of SplitMix64.
fn mix(mut word: u64) -> u64 {
    word = (word ^ (word >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    word = (word ^ (word >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    word ^ (word >> 31)
}

fn fingerprint(key: &[u8]) -> u128 {
    let mut lanes = [0x9e37_79b9_7f4a_7c15_u64, 0xc2b2_ae3d_27d4_eb4f ^ key.len() as u64];
    for chunk in key.chunks(8) {
        let mut word = [0; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        let word = u64::from_le_bytes(word);
        lanes[0] = mix(lanes[0] ^ word);
        lanes[1] = mix(lanes[1].wrapping_add(word).rotate_left(29));
    }
    // Never the mark of a free slot.
    (u128::from(lanes[0]) << 64 | u128::from(lanes[1])).max(1)
}

impl SeenSet {
    /// Room for `most` positions, at no more than half full.
    pub(super) fn new(most: u32) -> SeenSet {
        let slots = (most.max(1) as usize * 2).next_power_of_two();
        SeenSet { slots: vec![0; slots], len: 0 }
    }

    pub(super) fn len(&self) -> u32 {
        self.len
    }

    /// Adds the position written as `key`; false if it was there.
    pub(super) fn insert(&mut self, key: &[u8]) -> bool {
        let print = fingerprint(key);
        let mask = self.slots.len() - 1;
        let mut at = print as usize & mask;
        loop {
            match self.slots[at] {
                0 => break,
                held if held == print => return false,
                _ => at = (at + 1) & mask,
            }
        }
        self.slots[at] = print;
        self.len += 1;
        true
    }
}
