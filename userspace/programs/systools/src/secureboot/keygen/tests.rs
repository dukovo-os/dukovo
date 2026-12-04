// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use authenticode::Signer;
use authenticode::cert::Certificate;

use super::*;

const MADE: Time = Time { year: 2026, month: 12, day: 4, hour: 10, minute: 30, second: 5 };

#[test]
fn a_machine_key_is_a_new_2048_bit_key_with_a_certificate_of_its_own() {
    let first = machine_key(MADE).unwrap();
    let certificate = Certificate::parse(first.certificate()).unwrap();
    assert_eq!(certificate.common_name().as_deref(), Some("Dukovo machine key 2026-12-04"));
    assert_eq!(certificate.rsa_key().unwrap().bits(), BITS);
    assert!(certificate.is_signed_by(&certificate));
    assert!(!certificate.signs_code());
    // Each is new: another key, another serial number.
    let second = machine_key(MADE).unwrap();
    let other = Certificate::parse(second.certificate()).unwrap();
    assert_ne!(certificate.rsa_key(), other.rsa_key());
    assert_ne!(certificate.serial(), other.serial());
}

#[test]
fn a_db_key_says_it_signs_programs() {
    let pkcs8 = new_key().unwrap();
    let key = self_signed(&pkcs8, "host Secure Boot db 2026-12-04", Use::Programs, MADE).unwrap();
    let certificate = Certificate::parse(key.certificate()).unwrap();
    assert!(certificate.signs_code());
    let error = self_signed(&pkcs8, "", Use::Programs, MADE).unwrap_err();
    assert!(error.contains("common name"), "{error}");
}
