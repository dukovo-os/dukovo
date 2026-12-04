// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::process::Command;

use startup_image::pe::test_stub;

use super::*;
use crate::Signer;
use crate::cert::Certificate;
use crate::fixtures::{self, SIGNING_KEY};
use crate::key::KeyFile;
use crate::pe;
use crate::pkcs7::authenticode;

const MADE: Time = Time { year: 2026, month: 12, day: 4, hour: 10, minute: 30, second: 5 };

fn subject(common_name: &str, usage: Use) -> Subject<'_> {
    Subject { common_name, serial: [0xff; 16], made: MADE, usage }
}

fn run(command: &mut Command) -> (bool, String) {
    let output = command.output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), text)
}

#[test]
fn a_self_signed_certificate_names_its_key_and_says_what_it_signs() {
    for usage in [Use::Variables, Use::Programs] {
        let key =
            KeyFile::self_signed(SIGNING_KEY, &subject("Dukovo machine key 2026-12-04", usage))
                .unwrap();
        let certificate = Certificate::parse(key.certificate()).unwrap();
        assert_eq!(certificate.common_name().as_deref(), Some("Dukovo machine key 2026-12-04"));
        assert_eq!(certificate.issuer(), certificate.subject());
        assert!(certificate.is_signed_by(&certificate), "it verifies under its own key");
        let signing = Certificate::parse(fixtures::SIGNING).unwrap();
        assert_eq!(certificate.rsa_key(), signing.rsa_key(), "the key of the PKCS #8 file");
        assert!(!certificate.is_ca());
        let usage_bits = certificate.key_usage().unwrap();
        assert!(usage_bits.digital_signature && !usage_bits.key_cert_sign);
        assert_eq!(certificate.signs_code(), usage == Use::Programs);
        let key_id = certificate.subject_key_id().unwrap();
        assert_eq!(key_id.len(), 20);
        assert_eq!(certificate.authority_key_id(), Some(key_id));
        // 0xff bytes asked, a positive number of 16 bytes written.
        let mut serial = [0xff; 16];
        serial[0] = 0x7f;
        assert_eq!(certificate.serial(), serial);
        // What it signs verifies under it.
        let message = b"a write of PK";
        let signature = key.sign(message).unwrap();
        crate::key::verify(&certificate.rsa_key().unwrap(), message, &signature).unwrap();
    }
}

#[test]
fn the_validity_starts_when_the_key_was_made_and_has_no_end() {
    let key = KeyFile::self_signed(SIGNING_KEY, &subject("k", Use::Variables)).unwrap();
    let der = key.certificate();
    let find = |needle: &[u8]| der.windows(needle.len()).any(|window| window == needle);
    assert!(find(b"\x17\x0d261204103005Z"), "UTCTime for 2026");
    assert!(find(b"\x18\x0f99991231235959Z"), "GeneralizedTime with no end");
    let later = Subject { made: Time { year: 2050, ..MADE }, ..subject("k", Use::Variables) };
    let key = KeyFile::self_signed(SIGNING_KEY, &later).unwrap();
    let der = key.certificate();
    assert!(der.windows(17).any(|window| window == b"\x18\x0f20501204103005Z"));
}

#[test]
fn a_common_name_must_be_1_to_64_characters() {
    let long = "é".repeat(64);
    assert!(KeyFile::self_signed(SIGNING_KEY, &subject(&long, Use::Variables)).is_ok());
    for name in [String::new(), "x".repeat(65)] {
        let error = KeyFile::self_signed(SIGNING_KEY, &subject(&name, Use::Variables)).unwrap_err();
        assert!(error.to_string().contains("1 to 64 characters"), "{error}");
    }
}

#[test]
fn a_key_that_is_not_rsa_is_refused() {
    let error = KeyFile::self_signed(b"not a key", &subject("k", Use::Variables)).unwrap_err();
    assert!(matches!(error, Error::Key(_)), "{error}");
}

#[test]
fn openssl_reads_the_certificate_and_its_own_key_verifies_it() {
    if !fixtures::tool("openssl") {
        return;
    }
    let dir = fixtures::scratch("make-openssl");
    let key =
        KeyFile::self_signed(SIGNING_KEY, &subject("Owner db 2026-12-04", Use::Programs)).unwrap();
    let file = dir.join("db.der");
    std::fs::write(&file, key.certificate()).unwrap();
    let (ok, text) = run(Command::new("openssl")
        .args(["x509", "-inform", "DER", "-noout", "-text", "-in"])
        .arg(&file));
    assert!(ok, "{text}");
    for line in [
        "Version: 3 (0x2)",
        "Signature Algorithm: sha256WithRSAEncryption",
        "Issuer: CN=Owner db 2026-12-04",
        "Subject: CN=Owner db 2026-12-04",
        "Not After : Dec 31 23:59:59 9999 GMT",
        "Public-Key: (2048 bit)",
        "X509v3 Basic Constraints: critical",
        "X509v3 Key Usage: critical",
        "Digital Signature",
        "Code Signing",
    ] {
        // OpenSSL 3 writes a name's parts with spaces around `=`.
        assert!(text.replace(" = ", "=").contains(line), "openssl does not say {line:?}:\n{text}");
    }
    let pem = dir.join("db.pem");
    let (ok, text) = run(Command::new("openssl")
        .args(["x509", "-inform", "DER", "-in"])
        .arg(&file)
        .arg("-out")
        .arg(&pem));
    assert!(ok, "{text}");
    // A key variable's certificate is its own trust anchor, and firmware
    // has no clock it trusts.
    let (ok, text) = run(Command::new("openssl")
        .args(["verify", "-partial_chain", "-check_ss_sig", "-no_check_time", "-CAfile"])
        .arg(&pem)
        .arg(&pem));
    assert!(ok, "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_program_signed_by_a_db_key_verifies_against_its_certificate_as_firmware_checks() {
    let key =
        KeyFile::self_signed(SIGNING_KEY, &subject("Owner db 2026-12-04", Use::Programs)).unwrap();
    let image = test_stub();
    let content_info = authenticode(&pe::image_hash(&image).unwrap(), &key, &[]).unwrap();
    let signed = pe::add_signature(&image, &content_info).unwrap();
    let db = Certificate::parse(key.certificate()).unwrap();
    let verified = pe::verify(&signed, &[db]).unwrap();
    assert_eq!(verified.signer.as_deref(), Some("Owner db 2026-12-04"));
    if fixtures::tool("sbverify") {
        let dir = fixtures::scratch("make-sbverify");
        std::fs::write(dir.join("signed.efi"), &signed).unwrap();
        let pem = dir.join("db.pem");
        let der = dir.join("db.der");
        std::fs::write(&der, key.certificate()).unwrap();
        let (ok, text) = run(Command::new("openssl")
            .args(["x509", "-inform", "DER", "-in"])
            .arg(&der)
            .arg("-out")
            .arg(&pem));
        assert!(ok, "{text}");
        let (ok, text) =
            run(Command::new("sbverify").arg("--cert").arg(&pem).arg(dir.join("signed.efi")));
        assert!(ok, "sbverify: {text}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
