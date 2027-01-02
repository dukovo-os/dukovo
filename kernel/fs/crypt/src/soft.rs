// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! AES in software, and XTS with it.

use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
use aes::{Aes128, Aes256};

pub use aes::Block;

/// An AES key, expanded. Its users keep it boxed (`xts::expand` in the
/// kernel): its variants are of 704 and 960 bytes.
#[allow(clippy::large_enum_variant)]
pub enum Aes {
    /// Of 128 bits.
    Aes128(Aes128),
    /// Of 256 bits.
    Aes256(Aes256),
}

impl Aes {
    /// The key `key`, of 16 or 32 bytes; `None` for another length.
    pub fn new(key: &[u8]) -> Option<Aes> {
        match key.len() {
            16 => Aes::new_128(key),
            32 => Aes::new_256(key),
            _ => None,
        }
    }

    /// The key `key` of 128 bits; `None` for another length.
    pub fn new_128(key: &[u8]) -> Option<Aes> {
        Aes128::new_from_slice(key).ok().map(Aes::Aes128)
    }

    /// The key `key` of 256 bits; `None` for another length.
    pub fn new_256(key: &[u8]) -> Option<Aes> {
        Aes256::new_from_slice(key).ok().map(Aes::Aes256)
    }

    /// Encrypts `blocks`, each on its own.
    pub fn encrypt(&self, blocks: &mut [Block]) {
        match self {
            Aes::Aes128(aes) => aes.encrypt_blocks(blocks),
            Aes::Aes256(aes) => aes.encrypt_blocks(blocks),
        }
    }

    /// Decrypts `blocks`, each on its own.
    pub fn decrypt(&self, blocks: &mut [Block]) {
        match self {
            Aes::Aes128(aes) => aes.decrypt_blocks(blocks),
            Aes::Aes256(aes) => aes.decrypt_blocks(blocks),
        }
    }

    /// The bits of the key.
    pub fn bits(&self) -> u32 {
        match self {
            Aes::Aes128(_) => 128,
            Aes::Aes256(_) => 256,
        }
    }

    /// `value`, little-endian, encrypted.
    pub fn encrypt_value(&self, value: u128) -> u128 {
        let mut block = [Block::from(value.to_le_bytes())];
        self.encrypt(&mut block);
        u128::from_le_bytes(block[0].into())
    }
}

/// The blocks encrypted at once: the software AES takes four at a time.
pub const BATCH: usize = 32;

/// XTS (IEEE 1619) of one unit, `unit`, numbered `number`: each block
/// XORed with its tweak, encrypted or decrypted with `data`, and XORed
/// again. The first tweak is the number encrypted with `tweak`, and each
/// next one the last times x in GF(2^128).
pub fn xts(data: &Aes, tweak: &Aes, number: u64, unit: &mut [u8], encrypt: bool) {
    xts_part(data, tweak.encrypt_value(u128::from(number)), unit, encrypt);
}

/// [`xts`] of some of a unit's blocks, `part`, whose first tweak is `t`.
/// Returns the tweak of the block after them.
pub fn xts_part(data: &Aes, mut t: u128, part: &mut [u8], encrypt: bool) -> u128 {
    let mut blocks = [Block::default(); BATCH];
    let mut tweaks = [0u128; BATCH];
    for chunk in part.chunks_mut(16 * BATCH) {
        let (words, _) = chunk.as_chunks_mut::<16>();
        for ((word, block), kept) in words.iter().zip(&mut blocks).zip(&mut tweaks) {
            *kept = t;
            *block = Block::from((u128::from_le_bytes(*word) ^ t).to_le_bytes());
            t = (t << 1) ^ ((t >> 127) * 0x87);
        }
        let n = words.len();
        if encrypt {
            data.encrypt(&mut blocks[..n]);
        } else {
            data.decrypt(&mut blocks[..n]);
        }
        for ((word, block), kept) in words.iter_mut().zip(&blocks).zip(&tweaks) {
            *word = (u128::from_le_bytes((*block).into()) ^ kept).to_le_bytes();
        }
    }
    t
}
