// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A YubiKey's RSA key in slot 93 or 94 as an [`authenticode::Signer`],
//! and the certificates in `releases/keys/secure-boot/`.
//!
//! The signer keeps one run of the helper's `sign-each` for all its
//! signatures, which asks for the PIN once; slot 94's touch is cached for
//! 15 seconds, so one touch signs the boot programs signed together. When
//! a signature fails, the helper's own message is above it on the
//! terminal: a wrong PIN, a touch that timed out, a YubiKey pulled out.

use std::cell::RefCell;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use authenticode::Signer;
use base64::Engine as _;

use super::{CA_SLOT, SIGNING_SLOT};

/// A key held by a YubiKey, in slot 93 or 94, whose certificate is a file.
pub struct YubiKeySigner {
    helper: PathBuf,
    serial: u64,
    slot: &'static str,
    certificate: Vec<u8>,
    /// The helper's `sign-each`, from the first signature on.
    session: RefCell<Option<Session>>,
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
        Ok(YubiKeySigner::new(helper, serial, SIGNING_SLOT, certificate))
    }

    /// The CA's key on YubiKey `serial`, in slot 93, with the certificate
    /// `ca.pem` of the folder `keys`.
    ///
    /// # Errors
    ///
    /// If the certificate is not there or is not a certificate.
    pub fn authority(helper: &Path, serial: u64, keys: &Path) -> Result<YubiKeySigner, String> {
        let certificate = certificate_file(&keys.join("ca.pem"))?;
        Ok(YubiKeySigner::new(helper, serial, CA_SLOT, certificate))
    }

    fn new(helper: &Path, serial: u64, slot: &'static str, certificate: Vec<u8>) -> Self {
        YubiKeySigner {
            helper: helper.to_path_buf(),
            serial,
            slot,
            certificate,
            session: RefCell::new(None),
        }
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
        let mut session = self.session.borrow_mut();
        if session.is_none() {
            *session = Some(Session::start(&self.helper, self.serial, self.slot)?);
        }
        let Some(running) = session.as_mut() else {
            return Err(format!("YubiKey {}'s helper did not start", self.serial));
        };
        let signed = running.sign(message);
        if signed.is_err() {
            // A helper that failed once is done: its PIN or its YubiKey is
            // gone, and the next signature starts it again.
            if let Some(failed) = session.take() {
                failed.finish();
            }
        }
        signed.map_err(|why| format!("YubiKey {}: {why}", self.serial))
    }
}

impl Drop for YubiKeySigner {
    fn drop(&mut self) {
        if let Some(session) = self.session.get_mut().take() {
            session.finish();
        }
    }
}

/// A run of the helper's `sign-each`: a message in hex a line in, a
/// signature in hex a line out.
struct Session {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Session {
    fn start(helper: &Path, serial: u64, slot: &str) -> Result<Session, String> {
        let mut child = Command::new(helper)
            .args(["sign-each", &serial.to_string(), slot])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|err| format!("{}: {err}", helper.display()))?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{} gave no pipes", helper.display()));
        };
        Ok(Session { child, input, output: BufReader::new(output) })
    }

    fn sign(&mut self, message: &[u8]) -> Result<Vec<u8>, String> {
        writeln!(self.input, "{}", crate::list::hex(message))
            .and_then(|()| self.input.flush())
            .map_err(|_| "the helper stopped before it signed".to_string())?;
        let mut answer = String::new();
        let read = self.output.read_line(&mut answer).map_err(|err| err.to_string())?;
        if read == 0 {
            return Err("the helper stopped without a signature; its message is above".into());
        }
        crate::list::unhex(answer.trim())
            .filter(|signature| !signature.is_empty())
            .ok_or_else(|| "the helper printed no signature".into())
    }

    /// Ends the run: no more messages, and the helper is waited for.
    fn finish(self) {
        let Session { mut child, input, output } = self;
        drop(input);
        drop(output);
        // The helper ends when its input does; its status says nothing
        // the signatures did not.
        let _ = child.wait();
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
