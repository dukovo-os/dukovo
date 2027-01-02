// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a PIN and a derived secret cross the USB wire (CTAP 2.1, 6.5.6 and
//! 6.5.7): never as they are, but under a secret that this computer and the
//! key agree on for one conversation. Both of the protocols there are: the
//! second is what keys use since CTAP 2.1, and the first is all that older
//! ones have.
//!
//! The agreement keeps a PIN from whoever listens on the wire. It does not
//! tell this computer that it talks to the right key, and nothing here
//! claims so.

use aes::Aes256;
use cbc::cipher::block_padding::NoPadding;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use hmac::{Hmac, KeyInit, Mac};
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::{PublicKey, SecretKey};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use crate::{Error, random};

/// The bytes of a block of AES, which everything encrypted here is a
/// multiple of.
const BLOCK: usize = 16;

/// What a new PIN is filled up to, so that its length does not show.
const PADDED: usize = 64;

/// The shortest PIN a key takes, in characters.
pub const SHORTEST: usize = 4;

/// The longest PIN a key takes, in bytes of UTF-8.
pub const LONGEST: usize = PADDED - 1;

/// A PIN/UV auth protocol, by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// CTAP 2.0's: AES-CBC from an IV of zeroes, and proofs cut to 16 bytes.
    One = 1,
    /// CTAP 2.1's: a key for each purpose, a random IV, whole proofs.
    Two = 2,
}

impl Protocol {
    /// The newest of those that the key names, `numbers`, that is known
    /// here. A key that names none is from before they had numbers.
    #[must_use]
    pub fn of(numbers: &[u64]) -> Option<Protocol> {
        match numbers {
            [] => Some(Protocol::One),
            some if some.contains(&2) => Some(Protocol::Two),
            some => some.contains(&1).then_some(Protocol::One),
        }
    }
}

/// A point on P-256, as the keys' messages carry one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    /// Its first coordinate, big-endian.
    pub x: [u8; 32],
    /// Its second.
    pub y: [u8; 32],
}

/// What this computer and a key agreed on.
pub struct Shared {
    protocol: Protocol,
    /// What proofs are made with, and what is encrypted under. The same
    /// bytes in the first protocol.
    proof: Zeroizing<[u8; 32]>,
    encryption: Zeroizing<[u8; 32]>,
}

impl Shared {
    /// Agrees with the key whose point is `theirs`. Returns what was agreed
    /// on, and this side's point, which the key needs for the same.
    ///
    /// # Errors
    ///
    /// [`Error::Answer`] if `theirs` is not on the curve, and the error of a
    /// kernel that has no random bytes.
    pub fn agree(protocol: Protocol, theirs: &Point) -> Result<(Shared, Point), Error> {
        Shared::agree_with(protocol, theirs, &one_time_key()?)
    }

    /// [`Shared::agree`] with this side's key pair given, as the tests give
    /// one to compare with another's.
    fn agree_with(
        protocol: Protocol,
        theirs: &Point,
        once: &SecretKey,
    ) -> Result<(Shared, Point), Error> {
        let mut sec1 = [4; 65];
        sec1[1..33].copy_from_slice(&theirs.x);
        sec1[33..].copy_from_slice(&theirs.y);
        let theirs = PublicKey::from_sec1_bytes(&sec1).map_err(|_| Error::Answer)?;
        let agreed = p256::ecdh::diffie_hellman(once.to_nonzero_scalar(), theirs.as_affine());
        let agreed = agreed.raw_secret_bytes();
        let (proof, encryption) = match protocol {
            Protocol::One => {
                let key: [u8; 32] = Sha256::digest(agreed).into();
                let key = Zeroizing::new(key);
                (key.clone(), key)
            }
            Protocol::Two => {
                (derived(agreed, b"CTAP2 HMAC key"), derived(agreed, b"CTAP2 AES key"))
            }
        };
        let ours = once.public_key().to_sec1_point(false);
        let (Some(x), Some(y)) = (ours.x(), ours.y()) else { return Err(Error::Answer) };
        let ours = Point { x: (*x).into(), y: (*y).into() };
        Ok((Shared { protocol, proof, encryption }, ours))
    }

    /// `plain`, a whole number of blocks, encrypted for the key.
    ///
    /// # Errors
    ///
    /// If the kernel has no random bytes.
    pub fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, Error> {
        debug_assert!(plain.len().is_multiple_of(BLOCK));
        let mut iv = [0; BLOCK];
        let mut sent = Vec::with_capacity(BLOCK + plain.len());
        if self.protocol == Protocol::Two {
            random(&mut iv)?;
            sent.extend(iv);
        }
        let start = sent.len();
        sent.extend(plain);
        let cipher = cbc::Encryptor::<Aes256>::new(&(*self.encryption).into(), &iv.into());
        cipher
            .encrypt_padded::<NoPadding>(&mut sent[start..], plain.len())
            .map_err(|_| Error::Answer)?;
        Ok(sent)
    }

    /// What the key encrypted as `sent`.
    ///
    /// # Errors
    ///
    /// [`Error::Answer`] if that is no whole number of blocks.
    pub fn decrypt(&self, sent: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
        let (iv, sent) = match self.protocol {
            Protocol::One => ([0; BLOCK], sent),
            Protocol::Two => {
                let (iv, sent) = sent.split_first_chunk().ok_or(Error::Answer)?;
                (*iv, sent)
            }
        };
        let mut plain = Zeroizing::new(sent.to_vec());
        cbc::Decryptor::<Aes256>::new(&(*self.encryption).into(), &iv.into())
            .decrypt_padded::<NoPadding>(&mut plain)
            .map_err(|_| Error::Answer)?;
        Ok(plain)
    }

    /// The proof that `message` comes from whoever agreed with the key.
    #[must_use]
    pub fn prove(&self, message: &[u8]) -> Vec<u8> {
        proof(self.protocol, &*self.proof, message)
    }

    /// What of `pin` the key compares, encrypted.
    ///
    /// # Errors
    ///
    /// As [`Shared::encrypt`].
    pub fn pin_hash(&self, pin: &str) -> Result<Vec<u8>, Error> {
        let mut hash = Sha256::digest(pin.as_bytes());
        let sent = self.encrypt(&hash[..BLOCK]);
        hash.as_mut_slice().zeroize();
        sent
    }

    /// The new PIN `pin`, filled up and encrypted.
    ///
    /// # Errors
    ///
    /// [`Error::PinLength`] for one that no key takes, and as
    /// [`Shared::encrypt`].
    pub fn new_pin(&self, pin: &str) -> Result<Vec<u8>, Error> {
        if pin.chars().count() < SHORTEST || pin.len() > LONGEST || pin.contains('\0') {
            return Err(Error::PinLength);
        }
        let mut padded = Zeroizing::new([0; PADDED]);
        padded[..pin.len()].copy_from_slice(pin.as_bytes());
        self.encrypt(&*padded)
    }

    /// The token that the key gave for a PIN, as it encrypted it.
    ///
    /// # Errors
    ///
    /// [`Error::Answer`] if it is none of the length a token has.
    pub fn token(&self, sent: &[u8]) -> Result<Token, Error> {
        let token = self.decrypt(sent)?;
        let right = match self.protocol {
            Protocol::One => [16, 32].contains(&token.len()),
            Protocol::Two => token.len() == 32,
        };
        if right { Ok(Token { protocol: self.protocol, token }) } else { Err(Error::Answer) }
    }

    /// The protocol both speak.
    #[must_use]
    pub fn protocol(&self) -> Protocol {
        self.protocol
    }
}

/// What a key gave for its PIN, or for a finger on its reader: it shows
/// that the person is there in what is asked of the key next.
pub struct Token {
    protocol: Protocol,
    token: Zeroizing<Vec<u8>>,
}

impl Token {
    /// The proof that whoever has the token asks for `message`.
    #[must_use]
    pub fn prove(&self, message: &[u8]) -> Vec<u8> {
        proof(self.protocol, &self.token, message)
    }

    /// The protocol it is of.
    #[must_use]
    pub fn protocol(&self) -> Protocol {
        self.protocol
    }
}

/// `message`'s proof under `key` (the protocols' `authenticate`).
fn proof(protocol: Protocol, key: &[u8], message: &[u8]) -> Vec<u8> {
    let mut whole = hmac(key, message).to_vec();
    if protocol == Protocol::One {
        whole.truncate(16);
    }
    whole
}

fn hmac(key: &[u8], message: &[u8]) -> [u8; 32] {
    // HMAC takes a key of any length.
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key) else { return [0; 32] };
    mac.update(message);
    mac.finalize().into_bytes().into()
}

/// The second protocol's key for the purpose `what`: HKDF-SHA-256 (RFC
/// 5869) of what was agreed on with a salt of zeroes, of which one block is
/// all that is wanted.
fn derived(agreed: &[u8], what: &[u8]) -> Zeroizing<[u8; 32]> {
    let extracted = Zeroizing::new(hmac(&[0; 32], agreed));
    Zeroizing::new(hmac(&*extracted, &[what, &[1]].concat()))
}

/// A key pair for one agreement.
fn one_time_key() -> Result<SecretKey, Error> {
    loop {
        let mut bytes = Zeroizing::new([0; 32]);
        random(&mut *bytes)?;
        // Of all the numbers of 32 bytes, one in four thousand million is no
        // key on this curve.
        if let Ok(key) = SecretKey::from_slice(&*bytes) {
            return Ok(key);
        }
    }
}

#[cfg(test)]
mod tests;
