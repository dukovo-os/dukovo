// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a security key or card signs, and whether it did. authd makes each
//! challenge and checks each signature with the public key it kept, so
//! neither keysd(8) nor the device says yes for it. What is signed names the
//! purpose and the account: an answer to one question answers no other.

use accounts::security_keys::KeyUse;
use ring::rand::{SecureRandom as _, SystemRandom};
use ring::{digest, signature};
use x509_cert::der::Decode as _;
use x509_cert::der::asn1::ObjectIdentifier;
use x509_cert::spki::SubjectPublicKeyInfoRef;

use super::super::proofs::{self, Ceremony, Expected, Unproven};

/// The name that security keys make their credentials for. It is nobody's on
/// the web, so no page can ask a key for a proof that authd would take.
pub(super) const RELYING_PARTY: &str = "dukovo.local";

/// What every message starts with, so that a card's signature over one is
/// none over anything else that the card signs, as a TLS or SSH sign-in.
const LABEL: &[u8] = b"Dukovo security key 1\0";

/// What a challenge is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    /// Registering the key.
    Add,
    /// Standing in for the password.
    Use(KeyUse),
}

/// A challenge, which is answered once: it goes with the request that it was
/// made for.
#[derive(Debug)]
pub(super) struct Challenge {
    purpose: Purpose,
    account: u32,
    pub(super) random: [u8; 32],
}

/// Fresh random bytes.
pub(super) fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0u8; N];
    SystemRandom::new().fill(&mut bytes).map_err(|_| "no random bytes to be had".to_string())?;
    Ok(bytes)
}

pub(super) fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut hash = [0u8; 32];
    hash.copy_from_slice(digest::digest(&digest::SHA256, bytes).as_ref());
    hash
}

impl Challenge {
    /// A new one for `purpose`, by the account numbered `account`.
    pub(super) fn new(purpose: Purpose, account: u32) -> Result<Challenge, String> {
        Ok(Challenge { purpose, account, random: random()? })
    }

    /// What a card signs.
    pub(super) fn message(&self) -> Vec<u8> {
        let purpose = match self.purpose {
            Purpose::Add => "add",
            Purpose::Use(what) => what.word(),
        };
        // No word holds a NUL and the rest has one length, so no two
        // challenges give the same bytes.
        let account = self.account.to_be_bytes();
        [LABEL, purpose.as_bytes(), b"\0", &account, &self.random].concat()
    }

    /// The same for a security key, which signs a hash.
    pub(super) fn hash(&self) -> [u8; 32] {
        sha256(&self.message())
    }
}

/// What both of a security key's answers have to be: for Dukovo, by a person
/// who touched it and whom it checked.
fn expected(ceremony: Ceremony) -> Expected<'static> {
    Expected { ceremony, challenge: &[], origin: "", relying_party: RELYING_PARTY, verified: true }
}

/// A security key that was made: its public half as a COSE_Key, and its
/// count.
pub(super) fn made(auth_data: &[u8], credential: &[u8]) -> Result<(Vec<u8>, u32), String> {
    let new = proofs::new_credential(&expected(Ceremony::Create), auth_data)?;
    if new.id != credential {
        return Err("the new credential has two IDs".into());
    }
    Ok((new.key, new.count))
}

/// Checks a security key's answer to `challenge` with the `public` half and
/// the `count` that were kept: its count now.
pub(super) fn security_key(
    public: &[u8],
    count: u32,
    challenge: &Challenge,
    auth_data: &[u8],
    signature: &[u8],
) -> Result<u32, Unproven> {
    let expected = expected(Ceremony::Get);
    proofs::check_use(&expected, &challenge.hash(), auth_data, signature, public, count)
        .map(|used| used.count)
}

const RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const EC: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const P256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
const P384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.34");
const ED25519: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.112");

/// How the signatures of the card key `public`, a SubjectPublicKeyInfo, are
/// checked, and the key as ring takes it; `None` for a kind that no card's
/// key that signs has.
fn card_key(public: &[u8]) -> Option<(&'static dyn signature::VerificationAlgorithm, &[u8])> {
    let info = SubjectPublicKeyInfoRef::from_der(public).ok()?;
    let curve = || info.algorithm.parameters_oid().ok();
    let how: &dyn signature::VerificationAlgorithm = match info.algorithm.oid {
        RSA => &signature::RSA_PKCS1_2048_8192_SHA256,
        EC if curve() == Some(P256) => &signature::ECDSA_P256_SHA256_ASN1,
        EC if curve() == Some(P384) => &signature::ECDSA_P384_SHA256_ASN1,
        ED25519 => &signature::ED25519,
        _ => return None,
    };
    Some((how, info.subject_public_key.as_bytes()?))
}

/// Whether `public` is a card key's whose signatures can be checked.
pub(super) fn is_card_key(public: &[u8]) -> bool {
    card_key(public).is_some()
}

/// Checks that the card key `public` signed `challenge`.
pub(super) fn card(public: &[u8], challenge: &Challenge, signature: &[u8]) -> Result<(), String> {
    let (how, key) = card_key(public).ok_or("the card's key is of a kind that is not checked")?;
    signature::UnparsedPublicKey::new(how, key)
        .verify(&challenge.message(), signature)
        .map_err(|_| "the card's signature is not its key's".to_string())
}
