// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The little of DER (X.690) that the key writes: ECDSA signatures, and the
//! self-signed certificates of the card's keys (RFC 5280). PIV's data
//! objects are BER-TLV, which [`tlv`] writes too.

use p256::SecretKey;
use p256::ecdsa::signature::hazmat::PrehashSigner;
use p256::ecdsa::{Signature, SigningKey};

use crate::crypto;

const SEQUENCE: &[u8] = &[0x30];
const INTEGER: &[u8] = &[0x02];
const BIT_STRING: &[u8] = &[0x03];
const OCTET_STRING: &[u8] = &[0x04];
const OID: &[u8] = &[0x06];

/// 1.2.840.10045.4.3.2, ecdsa-with-SHA256.
const ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
/// 1.2.840.10045.2.1, ecPublicKey.
const EC_PUBLIC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
/// 1.2.840.10045.3.1.7, prime256v1.
const P256_CURVE: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
/// 2.5.4.3, commonName.
const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
/// 2.5.29.15, keyUsage.
const KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x0f];

/// A tag, the length, and the content.
pub fn tlv(tag: &[u8], content: &[u8]) -> Vec<u8> {
    let length = content.len().to_be_bytes();
    let significant = &length[length.iter().take_while(|&&byte| byte == 0).count()..];
    let mut out = tag.to_vec();
    if content.len() >= 0x80 {
        out.push(0x80 | significant.len() as u8);
        out.extend(significant);
    } else {
        out.push(content.len() as u8);
    }
    out.extend(content);
    out
}

fn sequence(parts: &[&[u8]]) -> Vec<u8> {
    tlv(SEQUENCE, &parts.concat())
}

/// A positive number, given big-endian.
fn integer(number: &[u8]) -> Vec<u8> {
    let digits = &number[number.iter().take_while(|&&byte| byte == 0).count()..];
    // A leading bit of 1 would make it negative.
    let sign: &[u8] = if digits.first().is_none_or(|&byte| byte >= 0x80) { &[0] } else { &[] };
    tlv(INTEGER, &[sign, digits].concat())
}

/// `key`'s ECDSA signature of a hash of 32 bytes, as DER's Ecdsa-Sig-Value.
pub fn sign(key: &SecretKey, hash: &[u8; 32]) -> Vec<u8> {
    let signature: Signature = SigningKey::from(key)
        .sign_prehash(hash)
        .expect("a hash of the field's length can be signed");
    let numbers = signature.to_bytes();
    sequence(&[&integer(&numbers[..32]), &integer(&numbers[32..])])
}

/// A certificate for `key`, signed by itself, with the key usage `usage`: a
/// bit string's content, the count of unused bits first.
pub fn certificate(key: &SecretKey, name: &str, usage: [u8; 2]) -> Vec<u8> {
    let algorithm = sequence(&[&tlv(OID, ECDSA_SHA256)]);
    let common = sequence(&[&tlv(OID, COMMON_NAME), &tlv(&[0x0c], name.as_bytes())]);
    let name = sequence(&[&tlv(&[0x31], &common)]);
    let (x, y) = crypto::coordinates(&key.public_key());
    let public = sequence(&[
        &sequence(&[&tlv(OID, EC_PUBLIC_KEY), &tlv(OID, P256_CURVE)]),
        &tlv(BIT_STRING, &[&[0, 4][..], &x, &y].concat()),
    ]);
    let validity = sequence(&[&tlv(&[0x17], b"250101000000Z"), &tlv(&[0x17], b"491231235959Z")]);
    // Critical, as RFC 5280 asks of the key usage.
    let extension = sequence(&[
        &tlv(OID, KEY_USAGE),
        &tlv(&[0x01], &[0xff]),
        &tlv(OCTET_STRING, &tlv(BIT_STRING, &usage)),
    ]);
    // A serial number that is positive and has no leading zero.
    let mut serial = crypto::random::<16>();
    serial[0] = serial[0] & 0x3f | 0x40;
    let body = sequence(&[
        // Version 3.
        &tlv(&[0xa0], &integer(&[2])),
        &integer(&serial),
        &algorithm,
        &name,
        &validity,
        &name,
        &public,
        &tlv(&[0xa3], &sequence(&[&extension])),
    ]);
    let signature = sign(key, &crypto::sha256(&[&body]));
    sequence(&[&body, &algorithm, &tlv(BIT_STRING, &[&[0][..], &signature].concat())])
}
