// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An XTS-AES key, used with the processor's instructions where it has
//! them, and in software elsewhere.

use core::ops::Range;

use radix_block::mem::{self, KBox, NoMemory};
pub use radix_hw::aes::Piece;
use radix_hw::aes::{self, XtsKey};
use radix_hw::vectors;

use crate::soft::{self, Aes, BATCH};

/// The most pieces encrypted with the vector registers lent once: sixteen
/// pages, 64 KiB, keep other threads off the CPU for some ten microseconds,
/// and some thirty where nothing of them is in the processor's cache yet.
const PIECES: usize = 16;

/// Why a key was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyError {
    /// It is not of 32 or 64 bytes.
    Length,
    /// Its two keys are the same, which tells an attacker who chooses what
    /// is written the tweaks (NIST SP 800-38E, FIPS 140-3 IG C.I).
    Same,
    /// Memory ran out.
    NoMemory,
}

impl From<NoMemory> for KeyError {
    fn from(_: NoMemory) -> KeyError {
        KeyError::NoMemory
    }
}

/// Which units pieces of a volume are: whole units of `bytes` each, the
/// first numbered `first` and each next one `step` further.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Units {
    /// Their size, a multiple of [`aes::LEAST`].
    pub bytes: usize,
    /// The first one's number.
    pub first: u64,
    /// From one's number to the next one's.
    pub step: u64,
}

/// An XTS-AES key.
pub struct Xts(Engine);

enum Engine {
    /// The processor's instructions.
    Processor(KBox<XtsKey>),
    /// Software: the key for the data, and the one for the tweaks.
    Software(KBox<Aes>, KBox<Aes>),
}

impl Xts {
    /// The key `key`: XTS-AES's two keys, 32 bytes for AES-128 and 64 for
    /// AES-256.
    pub fn new(key: &[u8]) -> Result<Xts, KeyError> {
        let (data, tweak) = halves(key)?;
        if let Some(key) = processor(key)? {
            return Ok(Xts(Engine::Processor(key)));
        }
        Ok(Xts(Engine::Software(expand(data)?, expand(tweak)?)))
    }

    /// The key `key`, used in software even where the processor has the
    /// instructions, for the tests that compare the two.
    #[cfg(test)]
    pub fn software(key: &[u8]) -> Result<Xts, KeyError> {
        let (data, tweak) = halves(key)?;
        Ok(Xts(Engine::Software(expand(data)?, expand(tweak)?)))
    }

    /// Whether the processor's instructions are used.
    pub fn is_fast(&self) -> bool {
        matches!(self.0, Engine::Processor(_))
    }

    /// Encrypts `pieces`, one after another, which together are `units`:
    /// each of at most a page, and whole units.
    pub fn encrypt(&self, units: Units, pieces: &mut dyn Iterator<Item = Piece<'_>>) {
        self.run(units, pieces, true);
    }

    /// Decrypts `pieces`, as [`Xts::encrypt`] encrypted them.
    pub fn decrypt(&self, units: Units, pieces: &mut dyn Iterator<Item = Piece<'_>>) {
        self.run(units, pieces, false);
    }

    fn run(&self, units: Units, pieces: &mut dyn Iterator<Item = Piece<'_>>, encrypt: bool) {
        let Units { bytes: unit, first, step } = units;
        let mut number = first;
        let mut next = |piece: &Piece<'_>| {
            let at = number;
            number = number.wrapping_add(step.wrapping_mul((piece.len() / unit) as u64));
            at
        };
        match &self.0 {
            Engine::Processor(key) => {
                let mut pieces = pieces.peekable();
                while pieces.peek().is_some() {
                    let ran = vectors::lend(&mut |vectors| {
                        for piece in pieces.by_ref().take(PIECES) {
                            let at = next(&piece);
                            if encrypt {
                                key.encrypt(vectors, piece, unit, at, step);
                            } else {
                                key.decrypt(vectors, piece, unit, at, step);
                            }
                        }
                    });
                    // It did for the key to be made.
                    assert!(ran, "the vector registers are no longer lent");
                }
            }
            Engine::Software(data, tweak) => {
                for mut piece in pieces {
                    let mut number = next(&piece);
                    for at in (0..piece.len()).step_by(unit) {
                        let tweak = tweak.encrypt_value(u128::from(number));
                        software(data, tweak, &mut piece, at..at + unit, encrypt);
                        number = number.wrapping_add(step);
                    }
                }
            }
        }
    }
}

/// The unit at `place` of `piece`, whose first tweak is `tweak`, in
/// software: some of its blocks at a time, in memory of their own, as
/// others may be changing the piece's.
#[inline(never)]
fn software(data: &Aes, tweak: u128, piece: &mut Piece<'_>, place: Range<usize>, encrypt: bool) {
    let mut blocks = [0; 16 * BATCH];
    let (mut tweak, end) = (tweak, place.end);
    for at in place.step_by(blocks.len()) {
        let blocks = &mut blocks[..(end - at).min(16 * BATCH)];
        piece.read(at, blocks);
        tweak = soft::xts_part(data, tweak, blocks, encrypt);
        piece.write(at, blocks);
    }
}

/// The two keys of `key`, if it can be one.
fn halves(key: &[u8]) -> Result<(&[u8], &[u8]), KeyError> {
    if !matches!(key.len(), 32 | 64) {
        return Err(KeyError::Length);
    }
    let (data, tweak) = key.split_at(key.len() / 2);
    if data == tweak { Err(KeyError::Same) } else { Ok((data, tweak)) }
}

/// `key` for the processor's instructions, if it has them.
#[inline(never)]
fn processor(key: &[u8]) -> Result<Option<KBox<XtsKey>>, NoMemory> {
    if !aes::present() {
        return Ok(None);
    }
    let mut made = mem::boxed(XtsKey::new())?;
    let mut set = false;
    vectors::lend(&mut |vectors| set = made.set(vectors, key));
    Ok(set.then_some(made))
}

/// An AES key of 16 or 32 bytes expanded, on the heap: one of 256 bits
/// takes 960 bytes in software, and its expansion as much again, so each
/// size is expanded in a frame of its own (the kernel's are held to 2 KiB,
/// ADR 0058).
pub fn expand(key: &[u8]) -> Result<KBox<Aes>, KeyError> {
    match key.len() {
        16 => expand_128(key),
        32 => expand_256(key),
        _ => Err(KeyError::Length),
    }
}

#[inline(never)]
fn expand_128(key: &[u8]) -> Result<KBox<Aes>, KeyError> {
    Ok(mem::boxed(Aes::new_128(key).ok_or(KeyError::Length)?)?)
}

#[inline(never)]
fn expand_256(key: &[u8]) -> Result<KBox<Aes>, KeyError> {
    Ok(mem::boxed(Aes::new_256(key).ok_or(KeyError::Length)?)?)
}
