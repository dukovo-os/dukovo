// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `secure-boot check-keys`: the certificates of
//! `releases/keys/secure-boot/` as the key ceremony makes them (ADR
//! 0965): the CA's, self-signed and RSA-2048 with a certificate-signing
//! key usage, and one for each YubiKey's signing key, which the CA
//! signed, with a digital-signature key usage and the code-signing
//! extended key usage. With the YubiKey helper, each certificate's key is
//! also the key in slot 94 of its YubiKey.
//!
//! What the certificate type does not report is not checked here: the
//! validity dates, the path length and whether an extension is marked
//! critical. The helper sets them (`tools/yubikey-piv.py`), and `openssl
//! x509 -text` shows them.

use std::path::Path;

use authenticode::cert::Certificate;

use super::signer::{certificate_file, pem_body};
use super::{CA_NAME, SIGNING_SLOT};
use crate::list::hex;
use crate::yubikey;

/// What the certificates checked as.
#[derive(Debug, PartialEq, Eq)]
pub struct Checked {
    /// The SHA-256 of the CA's certificate, the fingerprint the
    /// runbook's record holds.
    pub ca_sha256: String,
    /// The serial numbers of the YubiKeys whose signing certificates are
    /// there, in order.
    pub yubikeys: Vec<u64>,
}

/// Checks the certificates in `dir`; with `helper`, also that each one's
/// key is the key in slot 94 of its YubiKey.
///
/// # Errors
///
/// Every problem found, one to a line.
pub fn check(dir: &Path, helper: Option<&Path>) -> Result<Checked, String> {
    let ca_der = certificate_file(&dir.join("ca.pem"))?;
    let ca = Certificate::parse(&ca_der).map_err(|err| format!("ca.pem: {err}"))?;
    let mut problems = Vec::new();
    match std::fs::read(dir.join("ca.der")) {
        Ok(der) if der == ca_der => {}
        Ok(_) => problems.push("ca.der is not the certificate of ca.pem".to_string()),
        Err(err) => problems.push(format!("ca.der: {err}")),
    }
    check_ca(&ca, &mut problems);
    let serials = signing_serials(dir)?;
    if serials.is_empty() {
        problems.push("no yubikey-SERIAL.pem: no YubiKey's signing key is certified".into());
    }
    for &serial in &serials {
        let file = format!("yubikey-{serial}.pem");
        let der = certificate_file(&dir.join(&file))?;
        let certificate = Certificate::parse(&der).map_err(|err| format!("{file}: {err}"))?;
        let mut found = Vec::new();
        check_signing(&certificate, &ca, serial, &mut found);
        if let Some(helper) = helper {
            found.extend(check_slot(&certificate, helper, serial).err());
        }
        problems.extend(found.into_iter().map(|problem| format!("{file}: {problem}")));
    }
    if !problems.is_empty() {
        return Err(format!(
            "the Secure Boot keys in {} do not check:\n  {}",
            dir.display(),
            problems.join("\n  ")
        ));
    }
    let ca_sha256 = hex(ring::digest::digest(&ring::digest::SHA256, &ca_der).as_ref());
    Ok(Checked { ca_sha256, yubikeys: serials })
}

fn check_ca(ca: &Certificate<'_>, problems: &mut Vec<String>) {
    let mut wrong = |what: &str| problems.push(format!("ca.pem: {what}"));
    if ca.common_name().as_deref() != Some(CA_NAME) {
        wrong(&format!("its name is not {CA_NAME}"));
    }
    if ca.rsa_key().is_none_or(|key| key.bits() != 2048) {
        wrong("its key is not RSA-2048");
    }
    if !ca.is_signed_by(ca) {
        wrong("it is not signed by its own key with RSA and SHA-256");
    }
    if !ca.is_ca() {
        wrong("its basic constraints do not make it a CA");
    }
    if !ca.key_usage().is_some_and(|usage| usage.key_cert_sign) {
        wrong("its key usage does not allow signing certificates");
    }
    if ca.subject_key_id().is_none() {
        wrong("it has no subject key identifier");
    }
}

fn check_signing(
    certificate: &Certificate<'_>,
    ca: &Certificate<'_>,
    serial: u64,
    problems: &mut Vec<String>,
) {
    let mut wrong = |what: &str| problems.push(what.to_string());
    let name = format!("Dukovo Secure Boot signing (YubiKey {serial})");
    if certificate.common_name().as_deref() != Some(name.as_str()) {
        wrong(&format!("its name is not {name}"));
    }
    if certificate.rsa_key().is_none_or(|key| key.bits() != 2048) {
        wrong("its key is not RSA-2048");
    }
    if !certificate.is_signed_by(ca) {
        wrong("the CA did not sign it with RSA and SHA-256");
    }
    if certificate.is_ca() {
        wrong("it is a CA");
    }
    let usage = certificate.key_usage();
    if !usage.is_some_and(|usage| usage.digital_signature && !usage.key_cert_sign) {
        wrong("its key usage is not digital signature alone");
    }
    if !certificate.signs_code() {
        wrong("it does not allow code signing");
    }
    if certificate.subject_key_id().is_none() {
        wrong("it has no subject key identifier");
    }
    if certificate.authority_key_id().is_none()
        || certificate.authority_key_id() != ca.subject_key_id()
    {
        wrong("its authority key identifier is not the CA's key identifier");
    }
}

/// Checks that the key of `certificate` is the key in slot 94 of YubiKey
/// `serial`, as the helper's `public` prints it.
fn check_slot(certificate: &Certificate<'_>, helper: &Path, serial: u64) -> Result<(), String> {
    let pem =
        yubikey::run_helper(helper, &yubikey::helper_args("public", serial, SIGNING_SLOT), &[])?;
    let info = pem_body(&pem, "PUBLIC KEY")
        .ok_or_else(|| format!("the helper printed no public key for YubiKey {serial}"))?;
    let (modulus, exponent) = rsa_2048(&info).ok_or_else(|| {
        format!("the key in slot {SIGNING_SLOT} of YubiKey {serial} is not RSA-2048")
    })?;
    let same =
        certificate.rsa_key().is_some_and(|key| key.modulus == modulus && key.exponent == exponent);
    if same {
        Ok(())
    } else {
        Err(format!("its key is not the key in slot {SIGNING_SLOT} of YubiKey {serial}"))
    }
}

/// The modulus and exponent of an RSA-2048 `SubjectPublicKeyInfo` whose
/// exponent is 65537, as every YubiKey's key is, or `None` for any other
/// bytes.
fn rsa_2048(info: &[u8]) -> Option<(&[u8], &[u8])> {
    // SEQUENCE { SEQUENCE { rsaEncryption, NULL }, BIT STRING { SEQUENCE
    // { INTEGER n (257 bytes, the first zero), INTEGER 65537 } } }
    const HEAD: [u8; 33] = [
        0x30, 0x82, 0x01, 0x22, 0x30, 0x0d, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01,
        0x01, 0x01, 0x05, 0x00, 0x03, 0x82, 0x01, 0x0f, 0x00, 0x30, 0x82, 0x01, 0x0a, 0x02, 0x82,
        0x01, 0x01, 0x00,
    ];
    const EXPONENT: [u8; 5] = [0x02, 0x03, 0x01, 0x00, 0x01];
    let body = info.strip_prefix(&HEAD)?;
    let (modulus, rest) = body.split_at_checked(256)?;
    (rest == EXPONENT && modulus[0] & 0x80 != 0).then_some((modulus, &rest[2..]))
}

/// The serial numbers `yubikey-SERIAL.pem` files of `dir` name, in order.
fn signing_serials(dir: &Path) -> Result<Vec<u64>, String> {
    let entries = std::fs::read_dir(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let mut serials: Vec<u64> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            name.strip_prefix("yubikey-")?.strip_suffix(".pem")?.parse().ok()
        })
        .collect();
    serials.sort_unstable();
    Ok(serials)
}
