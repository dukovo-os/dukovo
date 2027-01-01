// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Authenticator data (WebAuthn Level 2, 6.1): what a key signs besides the
//! caller's own hash, in a registration and in every proof after it.

use sha2::{Digest, Sha256};

use crate::cbor::{self, Item};

/// The person touched the key.
pub const USER_PRESENT: u8 = 0x01;
/// The key checked who it was: a PIN or a finger.
pub const USER_VERIFIED: u8 = 0x04;
/// A new credential follows.
const ATTESTED: u8 = 0x40;
/// Extensions' answers follow.
const EXTENDED: u8 = 0x80;

/// The longest credential ID that WebAuthn allows.
pub const ID_MAX: usize = 1023;

/// Authenticator data, taken apart.
#[derive(Debug)]
pub struct AuthData<'a> {
    rp_hash: &'a [u8; 32],
    /// The flags, of which [`USER_PRESENT`] and [`USER_VERIFIED`] are the
    /// caller's business.
    pub flags: u8,
    /// How often the key has signed, as far as it counts.
    pub counter: u32,
    /// The new credential's ID and public key (a COSE key), in a
    /// registration.
    pub attested: Option<(&'a [u8], Item<'a>)>,
    /// What the extensions answered.
    pub extensions: Option<Item<'a>>,
}

impl<'a> AuthData<'a> {
    /// `bytes` as authenticator data, if they are that and nothing more.
    #[must_use]
    pub fn parse(bytes: &'a [u8]) -> Option<AuthData<'a>> {
        let (rp_hash, rest) = bytes.split_first_chunk::<32>()?;
        let (&[flags], rest) = rest.split_first_chunk()?;
        let (counter, mut rest) = rest.split_first_chunk()?;
        let attested = if flags & ATTESTED != 0 {
            // The model's 16 bytes, then the ID's length and the ID.
            let (_model, after) = rest.split_first_chunk::<16>()?;
            let (length, after) = after.split_first_chunk()?;
            let length = usize::from(u16::from_be_bytes(*length));
            if length == 0 || length > ID_MAX || length > after.len() {
                return None;
            }
            let (id, after) = after.split_at(length);
            let (key, used) = cbor::decode(after).ok()?;
            rest = &after[used..];
            Some((id, key))
        } else {
            None
        };
        let extensions = if flags & EXTENDED != 0 {
            let (extensions, used) = cbor::decode(rest).ok()?;
            rest = &rest[used..];
            Some(extensions)
        } else {
            None
        };
        let counter = u32::from_be_bytes(*counter);
        rest.is_empty().then_some(AuthData { rp_hash, flags, counter, attested, extensions })
    }

    /// Whether the data is for the relying party `rp`.
    #[must_use]
    pub fn is_for(&self, rp: &str) -> bool {
        self.rp_hash[..] == Sha256::digest(rp.as_bytes())[..]
    }
}
