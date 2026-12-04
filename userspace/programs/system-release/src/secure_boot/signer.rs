// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A YubiKey's RSA key in slot 93 or 94 as an [`authenticode::Signer`],
//! and the certificates in `releases/keys/secure-boot/`.
//!
//! The helper asks for the PIN and a touch on each signature. Slot 94's
//! touch is cached for 15 seconds, so one touch signs every boot program
//! of a release; the PIN is asked for each, since each signature is a
//! run of the helper.

use std::path::{Path, PathBuf};

use authenticode::Signer;
use base64::Engine as _;

use super::{CA_SLOT, SIGNING_SLOT};
use crate::yubikey;

/// A key held by a YubiKey, in slot 93 or 94, whose certificate is a file.
pub struct YubiKeySigner {
    helper: PathBuf,
    serial: u64,
    slot: &'static str,
    certificate: Vec<u8>,
}

impl YubiKeySigner {
    /// YubiKey `serial`'s signing key, in slot 94, with the certificate
    /// `yubikey-SERIAL.pem` of the folder `keys`.
    ///
    /// # Errors
    ///
    /// If the certificate is not there or is not a certificate.
    pub fn signing(helper: &Path, serial: u64, keys: &Path) -> Result<YubiKeySigner, String> {
        let certificate = certificate_file(&keys.join(format!("yubikey-{serial}.pem")))?;
        Ok(YubiKeySigner { helper: helper.to_path_buf(), serial, slot: SIGNING_SLOT, certificate })
    }

    /// The CA's key on YubiKey `serial`, in slot 93, with the certificate
    /// `ca.pem` of the folder `keys`.
    ///
    /// # Errors
    ///
    /// If the certificate is not there or is not a certificate.
    pub fn authority(helper: &Path, serial: u64, keys: &Path) -> Result<YubiKeySigner, String> {
        let certificate = certificate_file(&keys.join("ca.pem"))?;
        Ok(YubiKeySigner { helper: helper.to_path_buf(), serial, slot: CA_SLOT, certificate })
    }

    /// The YubiKey's serial number.
    #[must_use]
    pub fn serial(&self) -> u64 {
        self.serial
    }
}

impl Signer for YubiKeySigner {
    fn certificate(&self) -> &[u8] {
        &self.certificate
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        yubikey::sign_with(&self.helper, self.serial, self.slot, message)
    }
}

/// The DER of the certificate in `path`, which holds it in PEM or DER.
///
/// # Errors
///
/// If the file cannot be read or holds no certificate.
pub fn certificate_file(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let der = match std::str::from_utf8(&bytes) {
        Ok(text) if text.contains("-----BEGIN") => pem_body(text, "CERTIFICATE")
            .ok_or_else(|| format!("{}: no certificate in PEM", path.display()))?,
        _ => bytes,
    };
    authenticode::cert::Certificate::parse(&der)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    Ok(der)
}

/// The bytes of the first `label` block of `text`, a PEM file.
pub(crate) fn pem_body(text: &str, label: &str) -> Option<Vec<u8>> {
    let (begin, end) = (format!("-----BEGIN {label}-----"), format!("-----END {label}-----"));
    let body = text.split_once(&begin)?.1.split_once(&end)?.0;
    let body: String = body.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    base64::engine::general_purpose::STANDARD.decode(body).ok()
}
