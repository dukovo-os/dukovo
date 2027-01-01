// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the key computes, and the PIN/UV auth protocols as the authenticator
//! runs them (CTAP 2.1, 6.5.6 and 6.5.7).

use aes::Aes256;
use cbc::cipher::block_padding::NoPadding;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use hmac::{Hmac, KeyInit, Mac};
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::{PublicKey, SecretKey};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// The bytes of a block of AES.
const BLOCK: usize = 16;

/// Fresh bytes from the system.
pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    // A test device without random bytes has nothing to go on with.
    getrandom::fill(&mut bytes).expect("the system gives random bytes");
    bytes
}

/// A new key on P-256.
pub fn new_key() -> SecretKey {
    loop {
        // Of all numbers of 32 bytes, one in 2^32 is no key on this curve.
        if let Ok(key) = SecretKey::from_slice(&*Zeroizing::new(random::<32>())) {
            return key;
        }
    }
}

/// The two coordinates of a key's public point.
pub fn coordinates(key: &PublicKey) -> ([u8; 32], [u8; 32]) {
    let point = key.to_sec1_point(false);
    let mut x = [0; 32];
    let mut y = [0; 32];
    // An uncompressed point of a public key is 4, x, y.
    x.copy_from_slice(&point.as_bytes()[1..33]);
    y.copy_from_slice(&point.as_bytes()[33..]);
    (x, y)
}

/// The x coordinate that `ours` and `theirs` agree on.
pub fn agreed(ours: &SecretKey, theirs: &PublicKey) -> Zeroizing<[u8; 32]> {
    let shared = p256::ecdh::diffie_hellman(ours.to_nonzero_scalar(), theirs.as_affine());
    Zeroizing::new((*shared.raw_secret_bytes()).into())
}

pub fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

pub fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

/// Whether two secrets are the same, in a time that does not depend on
/// where they differ.
pub fn same(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).fold(0, |differ, (a, b)| differ | (a ^ b)) == 0
}

/// AES-256-CBC without padding over whole blocks; `None` for a part of one.
pub fn encrypt_cbc(key: &[u8; 32], iv: [u8; BLOCK], plain: &[u8]) -> Option<Vec<u8>> {
    let mut sent = plain.to_vec();
    cbc::Encryptor::<Aes256>::new(&(*key).into(), &iv.into())
        .encrypt_padded::<NoPadding>(&mut sent, plain.len())
        .ok()?;
    Some(sent)
}

pub fn decrypt_cbc(key: &[u8; 32], iv: [u8; BLOCK], sent: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let mut plain = Zeroizing::new(sent.to_vec());
    cbc::Decryptor::<Aes256>::new(&(*key).into(), &iv.into())
        .decrypt_padded::<NoPadding>(&mut plain)
        .ok()?;
    Some(plain)
}

/// What the platform and the key agreed on, in one of the two protocols.
pub struct Shared {
    /// 1 or 2.
    protocol: u8,
    proof: Zeroizing<[u8; 32]>,
    encryption: Zeroizing<[u8; 32]>,
}

impl Shared {
    /// From the x coordinate the agreement gave.
    pub fn new(protocol: u8, agreed: &[u8; 32]) -> Shared {
        let (proof, encryption) = if protocol == 1 {
            let key = Zeroizing::new(sha256(&[agreed]));
            (key.clone(), key)
        } else {
            // HKDF-SHA-256 (RFC 5869) with a salt of zeroes, one block.
            let extracted = Zeroizing::new(hmac(&[0; 32], &[agreed]));
            let derive = |what: &[u8]| Zeroizing::new(hmac(&*extracted, &[what, &[1]]));
            (derive(b"CTAP2 HMAC key"), derive(b"CTAP2 AES key"))
        };
        Shared { protocol, proof, encryption }
    }

    pub fn encrypt(&self, plain: &[u8]) -> Option<Vec<u8>> {
        if self.protocol == 1 {
            return encrypt_cbc(&self.encryption, [0; BLOCK], plain);
        }
        let iv = random::<BLOCK>();
        let sent = encrypt_cbc(&self.encryption, iv, plain)?;
        Some([&iv[..], &sent].concat())
    }

    pub fn decrypt(&self, sent: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        if self.protocol == 1 {
            return decrypt_cbc(&self.encryption, [0; BLOCK], sent);
        }
        let (iv, sent) = sent.split_first_chunk()?;
        decrypt_cbc(&self.encryption, *iv, sent)
    }

    /// The key proofs are made with, for a test to make them as a platform
    /// does.
    #[cfg(test)]
    pub fn proof_key(&self) -> &[u8] {
        &*self.proof
    }

    pub fn verify(&self, message: &[u8], proof: &[u8]) -> bool {
        verify(self.protocol, &*self.proof, message, proof)
    }
}

/// The protocols' `verify`: the first cuts the HMAC to 16 bytes.
pub fn verify(protocol: u8, key: &[u8], message: &[u8], proof: &[u8]) -> bool {
    let whole = hmac(key, &[message]);
    let length = if protocol == 1 { 16 } else { 32 };
    same(&whole[..length], proof)
}
