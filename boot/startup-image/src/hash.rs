// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SHA-256 of the files a startup image names (ADR 0961).
//!
//! The stub reads each file in pieces of [`PIECE_SIZE`], so that no second
//! copy of the file is needed to hash it, and feeds every piece to a
//! [`Sha256`] as it lands in memory. `ob` hashes whole files with
//! [`Sha256::update`] in one call. This is the only module that names the
//! `sha2` crate, so the stub and `ob` need no dependency of their own.
//!
//! A hash that differs from the one in `.modules` stops the start with the
//! file's name and "damaged" (boot test `boot-manager-fallback`).

use alloc::string::String;

use sha2::Digest;

/// How much of a file the stub reads in one firmware call: 1 MiB.
pub const PIECE_SIZE: usize = 1 << 20;

/// A SHA-256 computation in progress.
#[derive(Clone, Default)]
pub struct Sha256(sha2::Sha256);

impl Sha256 {
    /// Adds the next piece of the file. Pieces may be of any length.
    pub fn update(&mut self, piece: &[u8]) {
        self.0.update(piece);
    }

    /// The hash of everything added.
    pub fn finish(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

/// The 64 lowercase hex digits `.modules` writes a hash as.
pub fn to_hex(hash: &[u8; 32]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(64);
    for byte in hash {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0xf)]));
    }
    text
}

/// The hash `text` spells, or `None` unless it is exactly 64 lowercase hex
/// digits.
pub fn from_hex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut hash = [0u8; 32];
    for (byte, [high, low]) in hash.iter_mut().zip(text.as_bytes().as_chunks::<2>().0) {
        *byte = (digit(*high)? << 4) | digit(*low)?;
    }
    Some(hash)
}

fn digit(character: u8) -> Option<u8> {
    match character {
        b'0'..=b'9' => Some(character - b'0'),
        b'a'..=b'f' => Some(character - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
