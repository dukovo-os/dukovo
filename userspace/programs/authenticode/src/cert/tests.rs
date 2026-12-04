// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::fixtures::{CA, SIGNING};

#[test]
fn the_test_ca_is_a_ca_that_signs_certificates() {
    let ca = Certificate::parse(CA).unwrap();
    assert_eq!(ca.common_name().as_deref(), Some("Dukovo Secure Boot test CA"));
    assert!(ca.is_ca());
    assert_eq!(ca.key_usage(), Some(KeyUsage { digital_signature: false, key_cert_sign: true }));
    assert!(!ca.signs_code());
    assert_eq!(ca.rsa_key().unwrap().bits(), 2048);
    assert_eq!(ca.rsa_key().unwrap().exponent, [0x01, 0x00, 0x01]);
    assert_eq!(ca.issuer(), ca.subject());
    assert_eq!(ca.der(), CA);
    assert!(ca.is_signed_by(&ca), "self-signed");
}

#[test]
fn the_test_signing_key_signs_code_and_is_certified_by_the_ca() {
    let (ca, signing) = (Certificate::parse(CA).unwrap(), Certificate::parse(SIGNING).unwrap());
    assert_eq!(signing.common_name().as_deref(), Some("Dukovo Secure Boot test signing"));
    assert!(!signing.is_ca());
    assert_eq!(
        signing.key_usage(),
        Some(KeyUsage { digital_signature: true, key_cert_sign: false })
    );
    assert!(signing.signs_code());
    assert_eq!(signing.issuer(), ca.subject());
    assert_eq!(signing.authority_key_id(), ca.subject_key_id());
    assert!(signing.subject_key_id().is_some());
    assert_eq!(
        signing.serial(),
        [0x44, 0x55, 0x4b, 0x4f, 0x54, 0x45, 0x53, 0x54, 0x53, 0x49, 0x00, 0x01]
    );
    assert!(signing.is_signed_by(&ca));
    assert!(!signing.is_signed_by(&signing));
    assert!(!ca.is_signed_by(&signing));
}

#[test]
fn a_changed_certificate_does_not_verify() {
    let ca = Certificate::parse(CA).unwrap();
    // A byte of the subject's name, inside what the CA signed.
    let mut changed = SIGNING.to_vec();
    let at = changed.windows(4).position(|window| window == b"test").unwrap();
    changed[at] = b'T';
    let changed = Certificate::parse(&changed).unwrap();
    assert!(!changed.is_signed_by(&ca));
}

#[test]
fn any_damage_is_an_error_never_a_panic() {
    for end in 0..SIGNING.len() {
        assert!(Certificate::parse(&SIGNING[..end]).is_err(), "{end} bytes");
    }
    let mut longer = SIGNING.to_vec();
    longer.push(0);
    assert_eq!(Certificate::parse(&longer).unwrap_err(), Error::Der("a certificate"));
    for at in 0..SIGNING.len() {
        let mut changed = SIGNING.to_vec();
        changed[at] ^= 0x41;
        // Read or refused, but never a panic.
        let _ = Certificate::parse(&changed).map(|certificate| certificate.common_name());
    }
}

#[test]
fn a_name_in_bmp_is_read() {
    let name: Vec<u8> = "Ünïcode".encode_utf16().flat_map(u16::to_be_bytes).collect();
    let value = der::Element { tag: der::BMP_STRING, content: &name, whole: &[] };
    assert_eq!(text(value).as_deref(), Some("Ünïcode"));
    let odd = der::Element { tag: der::BMP_STRING, content: &name[1..], whole: &[] };
    assert_eq!(text(odd), None);
}
