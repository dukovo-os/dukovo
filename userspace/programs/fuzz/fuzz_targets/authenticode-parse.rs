// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `authenticode` reads of Secure Boot's signatures and key variables,
//! which come from a file on a disk or a firmware variable that anything
//! may have written: a PE file's Authenticode hash and certificate table,
//! each signature in it read and checked against the test CA, a signature
//! on its own, a certificate, and the signature lists of PK, KEK, db and
//! dbx. The input is each of them in turn. The target asks that no input
//! panics, that a file stripped of its signatures has the hash it had, and
//! that a list written back reads the same.

#![forbid(unsafe_code)]
#![no_main]

use authenticode::cert::Certificate;
use authenticode::{esl, pe, pkcs7};
use libfuzzer_sys::fuzz_target;

/// The test CA, which the signed seed chains to.
const CA: &[u8] = include_bytes!("../../../../tools/test-keys/secure-boot/ca.der");

/// Reads what a signature holds and checks it.
fn read_signature(signature: &pkcs7::Signature<'_>, ca: &Certificate<'_>) {
    let _ = signature.image_hash();
    let _ = signature.certificates().len();
    if let Ok(signer) = signature.verify() {
        read_certificate(signer, ca);
    }
}

/// Reads every part of a certificate a check reads.
fn read_certificate(certificate: &Certificate<'_>, ca: &Certificate<'_>) {
    let _ = certificate.common_name();
    let _ = certificate.rsa_key().map(|key| key.bits());
    let _ = (certificate.is_ca(), certificate.key_usage(), certificate.signs_code());
    let _ = (certificate.subject_key_id(), certificate.authority_key_id());
    let _ = certificate.is_signed_by(ca);
}

fuzz_target!(|data: &[u8]| {
    let ca = Certificate::parse(CA).expect("the test CA reads");
    if let Ok(hash) = pe::image_hash(data) {
        let stripped = pe::strip(data).expect("a file that hashes strips");
        assert_eq!(pe::image_hash(&stripped), Ok(hash));
    }
    if let Ok(signatures) = pe::signatures(data) {
        for content_info in signatures {
            if let Ok(signature) = pkcs7::Signature::parse(content_info) {
                read_signature(&signature, &ca);
            }
        }
    }
    let _ = pe::verify(data, std::slice::from_ref(&ca));
    if let Ok(signature) = pkcs7::Signature::parse(data) {
        read_signature(&signature, &ca);
    }
    if let Ok(certificate) = Certificate::parse(data) {
        read_certificate(&certificate, &ca);
    }
    if let Ok(lists) = esl::parse(data) {
        for list in lists {
            if let Ok(bytes) = esl::write(list.kind, &list.entries) {
                assert_eq!(esl::parse(&bytes), Ok(vec![list]));
            }
        }
    }
});
