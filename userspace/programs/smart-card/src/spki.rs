// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A public key as a SubjectPublicKeyInfo (RFC 5280): found in a certificate,
//! or made from the bare key that a card gives. Nothing else of a certificate
//! is read, and nothing is verified: the caller keeps the key it trusts.

use crate::piv::Algorithm;
use crate::tlv::{self, Tlv};

const SEQUENCE: u8 = 0x30;
const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const NULL: u8 = 0x05;
const OBJECT: u8 = 0x06;
const VERSION: u32 = 0xa0;

// The contents of the object identifiers.
const RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
const EC: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const P384: &[u8] = &[0x2b, 0x81, 0x04, 0x00, 0x22];
const ED25519: &[u8] = &[0x2b, 0x65, 0x70];

fn read(input: &[u8], tag: u8) -> Option<(Tlv<'_>, &[u8])> {
    tlv::next(input).filter(|(object, _)| object.tag == u32::from(tag))
}

/// The SubjectPublicKeyInfo of the DER certificate `certificate`, whole.
pub(crate) fn of_certificate(certificate: &[u8]) -> Option<&[u8]> {
    let (outer, _) = read(certificate, SEQUENCE)?;
    let (to_be_signed, _) = read(outer.value, SEQUENCE)?;
    let mut rest = to_be_signed.value;
    // Version 1 certificates leave the version out.
    if let Some((first, after)) = tlv::next(rest)
        && first.tag == VERSION
    {
        rest = after;
    }
    // Serial number, signature algorithm, issuer, validity and subject.
    for _ in 0..5 {
        rest = tlv::next(rest)?.1;
    }
    Some(read(rest, SEQUENCE)?.0.whole)
}

/// The number that the bytes of an INTEGER or of a card say, without the
/// zeros before it.
fn trimmed(number: &[u8]) -> &[u8] {
    let zeros = number.iter().take_while(|&&byte| byte == 0).count();
    &number[zeros..]
}

/// The bytes a BIT STRING of whole bytes holds.
fn bits(input: &[u8]) -> Option<&[u8]> {
    let (string, _) = read(input, BIT_STRING)?;
    string.value.strip_prefix(&[0])
}

/// A public key, taken apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Public<'a> {
    /// An RSA key's modulus and public exponent, without zeros before them.
    Rsa(&'a [u8], &'a [u8]),
    /// The uncompressed point of a key on P-256 or P-384.
    Point(&'a [u8]),
    /// An Ed25519 key.
    Ed25519(&'a [u8; 32]),
}

/// Takes the DER SubjectPublicKeyInfo `spki` apart; `None` for a key that no
/// PIV card of this system signs with.
#[must_use]
pub fn public(spki: &[u8]) -> Option<(Algorithm, Public<'_>)> {
    let (outer, _) = read(spki, SEQUENCE)?;
    let (identifier, rest) = read(outer.value, SEQUENCE)?;
    let (kind, parameters) = read(identifier.value, OBJECT)?;
    let key = bits(rest)?;
    match kind.value {
        RSA => {
            let (pair, _) = read(key, SEQUENCE)?;
            let (modulus, rest) = read(pair.value, INTEGER)?;
            let (exponent, _) = read(rest, INTEGER)?;
            let modulus = trimmed(modulus.value);
            Some((Algorithm::rsa(modulus.len())?, Public::Rsa(modulus, trimmed(exponent.value))))
        }
        EC => {
            let algorithm = match read(parameters, OBJECT)?.0.value {
                P256 => Algorithm::P256,
                P384 => Algorithm::P384,
                _ => return None,
            };
            algorithm.is_point(key).then_some((algorithm, Public::Point(key)))
        }
        ED25519 => Some((Algorithm::Ed25519, Public::Ed25519(key.try_into().ok()?))),
        _ => None,
    }
}

/// Which kind of key `spki` holds.
pub(crate) fn algorithm(spki: &[u8]) -> Option<Algorithm> {
    public(spki).map(|(algorithm, _)| algorithm)
}

/// The two numbers of an ECDSA signature, r and s, as the contents of their
/// DER INTEGERs, which are also what an SSH `mpint` holds.
#[must_use]
pub fn ecdsa_numbers(signature: &[u8]) -> Option<(&[u8], &[u8])> {
    let (pair, _) = read(signature, SEQUENCE)?;
    let (r, rest) = read(pair.value, INTEGER)?;
    let (s, _) = read(rest, INTEGER)?;
    Some((r.value, s.value))
}

fn wrap(identifier: &[&[u8]], key: &[u8]) -> Vec<u8> {
    let identifier = tlv::object(SEQUENCE, identifier);
    let key = tlv::object(BIT_STRING, &[&[0], key]);
    tlv::object(SEQUENCE, &[&identifier, &key])
}

fn integer(number: &[u8]) -> Vec<u8> {
    let number = trimmed(number);
    // A zero goes before a first bit that would make it negative.
    let sign: &[u8] = if number.first().is_none_or(|&byte| byte & 0x80 != 0) { &[0] } else { &[] };
    tlv::object(INTEGER, &[sign, number])
}

/// The SubjectPublicKeyInfo of a key of `algorithm` that a card gives as the
/// objects of its public key (SP 800-73-4, generate asymmetric key pair: 81
/// modulus and 82 exponent, or 86 point).
pub(crate) fn of_card_key(algorithm: Algorithm, objects: &[u8]) -> Option<Vec<u8>> {
    let spki = match algorithm {
        Algorithm::Rsa2048 | Algorithm::Rsa3072 | Algorithm::Rsa4096 => {
            let modulus = tlv::find(objects, 0x81)?;
            let exponent = tlv::find(objects, 0x82)?;
            if Some(trimmed(modulus).len()) != algorithm.modulus() || exponent.len() > 8 {
                return None;
            }
            let pair = tlv::object(SEQUENCE, &[&integer(modulus), &integer(exponent)]);
            wrap(&[&tlv::object(OBJECT, &[RSA]), &tlv::object(NULL, &[])], &pair)
        }
        Algorithm::P256 | Algorithm::P384 => {
            let point = tlv::find(objects, 0x86).filter(|point| algorithm.is_point(point))?;
            let curve = if algorithm == Algorithm::P256 { P256 } else { P384 };
            wrap(&[&tlv::object(OBJECT, &[EC]), &tlv::object(OBJECT, &[curve])], point)
        }
        Algorithm::Ed25519 => {
            let key = tlv::find(objects, 0x86).filter(|key| key.len() == 32)?;
            wrap(&[&tlv::object(OBJECT, &[ED25519])], key)
        }
    };
    Some(spki)
}
