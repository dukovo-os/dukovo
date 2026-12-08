// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::fixtures::{self, CA, SIGNING};

const HASH: [u8; 32] = [0x3c; 32];

#[test]
fn a_signature_reads_back_with_its_hash_and_signer() {
    let made = authenticode(&HASH, &fixtures::signing(), &[CA]).unwrap();
    let signature = Signature::parse(&made).unwrap();
    assert_eq!(signature.image_hash(), HASH);
    assert_eq!(signature.certificates().len(), 2);
    let signer = signature.verify().unwrap();
    assert_eq!(signer.der(), SIGNING);
    // The same inputs give the same bytes: PKCS #1 v1.5 has no randomness.
    assert_eq!(authenticode(&HASH, &fixtures::signing(), &[CA]).unwrap(), made);
}

/// A signer that claims one certificate and signs with another's key.
struct Mismatched;

impl Signer for Mismatched {
    fn certificate(&self) -> &[u8] {
        SIGNING
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        fixtures::ca().sign(message)
    }
}

/// A signer that gives too few bytes.
struct Short;

impl Signer for Short {
    fn certificate(&self) -> &[u8] {
        SIGNING
    }

    fn sign(&self, _: &[u8]) -> Result<Vec<u8>, String> {
        Ok(vec![0; 255])
    }
}

#[test]
fn a_signature_by_another_key_or_of_the_wrong_length_is_refused() {
    assert_eq!(
        authenticode(&HASH, &Mismatched, &[]).unwrap_err(),
        Error::NotVerified("the signature the signer made, with its certificate")
    );
    assert_eq!(
        authenticode(&HASH, &Short, &[]).unwrap_err(),
        Error::Key("the signer gave a signature of 255 bytes, where its key's are 256".into())
    );
}

#[test]
fn a_changed_attribute_or_content_does_not_verify() {
    let made = authenticode(&HASH, &fixtures::signing(), &[]).unwrap();
    // The image hash inside the signed content.
    let mut content = made.clone();
    let at = content.windows(32).position(|window| window == HASH).unwrap();
    content[at] ^= 1;
    assert_eq!(
        Signature::parse(&content).unwrap().verify().unwrap_err(),
        Error::NotVerified("the signed digest of the signature's content")
    );
    // The last byte of the signature.
    let mut signature = made.clone();
    *signature.last_mut().unwrap() ^= 1;
    assert_eq!(
        Signature::parse(&signature).unwrap().verify().unwrap_err(),
        Error::NotVerified("an RSA signature")
    );
}

#[test]
fn any_damage_is_an_error_never_a_panic() {
    let made = authenticode(&HASH, &fixtures::signing(), &[]).unwrap();
    for end in 0..made.len() {
        assert!(Signature::parse(&made[..end]).is_err(), "{end} bytes");
    }
    for at in 0..made.len() {
        let mut changed = made.clone();
        changed[at] ^= 0x41;
        let _ = Signature::parse(&changed).map(|signature| signature.verify().is_ok());
    }
}
