// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keys of the smart cards at this computer, which keysd(8) has (ADR
//! 0989). They are offered whether or not their card is unlocked, and sign
//! while it is unlocked for this person, with `security-key unlock`. A card
//! that refuses is in keysd's log.

use keysd::client::Client;
use keysd::protocol::{Done, KeyId, Line, Request};
use sha2::{Digest as _, Sha256, Sha384, Sha512};
use smart_card::piv::{Algorithm, Hash, prepared};
use smart_card::spki::{self, Public};

use crate::protocol::{self, put_string};

/// The slots whose keys sign without the PIN each time, which nobody asks
/// for here: that of the card's holder, and that of the card itself. The
/// others are for signatures that bind, and for encryption.
const SLOTS: [&str; 2] = ["9a", "9e"];

/// A key of a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardKey {
    /// The name keysd has for it.
    id: KeyId,
    algorithm: Algorithm,
    /// Its public form, as SSH sends one.
    pub public: Vec<u8>,
    /// Where it is.
    pub comment: String,
}

/// The name of a key of `algorithm` in SSH, and for ECDSA that of its
/// curve.
fn names(algorithm: Algorithm) -> (&'static [u8], &'static [u8]) {
    match algorithm {
        Algorithm::Rsa2048 | Algorithm::Rsa3072 | Algorithm::Rsa4096 => (b"ssh-rsa", b""),
        Algorithm::P256 => (b"ecdsa-sha2-nistp256", b"nistp256"),
        Algorithm::P384 => (b"ecdsa-sha2-nistp384", b"nistp384"),
        Algorithm::Ed25519 => (b"ssh-ed25519", b""),
    }
}

/// Adds the positive number `bytes`, which has no zeros before it, as an
/// `mpint` (RFC 4251, 5).
fn put_number(to: &mut Vec<u8>, bytes: &[u8]) {
    let sign: &[u8] = if bytes.first().is_some_and(|byte| byte & 0x80 != 0) { &[0] } else { &[] };
    put_string(to, &[sign, bytes].concat());
}

/// The key that the SubjectPublicKeyInfo `public` is, as SSH sends one.
fn ssh_form(public: &[u8]) -> Option<(Algorithm, Vec<u8>)> {
    let (algorithm, key) = spki::public(public)?;
    let (name, curve) = names(algorithm);
    let mut form = Vec::new();
    put_string(&mut form, name);
    match key {
        Public::Rsa(modulus, exponent) => {
            put_number(&mut form, exponent);
            put_number(&mut form, modulus);
        }
        Public::Point(point) => {
            put_string(&mut form, curve);
            put_string(&mut form, point);
        }
        Public::Ed25519(key) => put_string(&mut form, key),
    }
    Some((algorithm, form))
}

/// The keys that keysd at the other end of `keysd` has and that sign for
/// SSH, those that say who the holder is first.
pub fn keys(keysd: &mut Client) -> Vec<CardKey> {
    let lines = keysd.lines(&Request::CardKeys).unwrap_or_default();
    let of_slot = |wanted: &str| {
        let keys = lines.iter().filter_map(|line| match line {
            Line::Key { reader, slot, public, .. } if slot == wanted => {
                let (algorithm, form) = ssh_form(public)?;
                let id = Sha256::digest(public).into();
                let comment = format!("PIV slot {slot} ({reader})");
                Some(CardKey { id, algorithm, public: form, comment })
            }
            _ => None,
        });
        keys.collect::<Vec<_>>()
    };
    SLOTS.into_iter().flat_map(of_slot).collect()
}

/// `data` signed by `key`, as the answer's field, if its card is unlocked.
/// `flags` choose RSA's hash.
pub fn sign(keysd: &mut Client, key: &CardKey, data: &[u8], flags: u32) -> Option<Vec<u8>> {
    let digest = |hash| -> Option<Vec<u8>> {
        let digest = match hash {
            Hash::Sha256 => Sha256::digest(data).to_vec(),
            Hash::Sha384 => Sha384::digest(data).to_vec(),
            Hash::Sha512 => Sha512::digest(data).to_vec(),
        };
        prepared(key.algorithm, hash, &digest).ok()
    };
    let (name, input): (&[u8], _) = match key.algorithm {
        Algorithm::Ed25519 => (names(key.algorithm).0, data.to_vec()),
        Algorithm::P256 => (names(key.algorithm).0, digest(Hash::Sha256)?),
        Algorithm::P384 => (names(key.algorithm).0, digest(Hash::Sha384)?),
        // RSA's old SHA-1 form is not made.
        _ if flags & protocol::RSA_SHA2_512 != 0 => (b"rsa-sha2-512", digest(Hash::Sha512)?),
        _ if flags & protocol::RSA_SHA2_256 != 0 => (b"rsa-sha2-256", digest(Hash::Sha256)?),
        _ => return None,
    };
    let request = Request::Sign { key: key.id, input, pin: None };
    let Ok(Done::Signed(signature)) = keysd.ask(&request, &mut |_| {}) else { return None };
    let signature = match key.algorithm {
        Algorithm::P256 | Algorithm::P384 => {
            let (r, s) = spki::ecdsa_numbers(&signature)?;
            let mut pair = Vec::new();
            put_string(&mut pair, r);
            put_string(&mut pair, s);
            pair
        }
        _ => signature,
    };
    let mut blob = Vec::new();
    put_string(&mut blob, name);
    put_string(&mut blob, &signature);
    let mut field = Vec::new();
    put_string(&mut field, &blob);
    Some(field)
}

#[cfg(test)]
mod tests;
