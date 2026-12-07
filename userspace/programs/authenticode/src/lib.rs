// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Signatures for UEFI Secure Boot (ADR 0966), in Dukovo's own code: what
//! a release, `ob` and `secureboot`(8) sign and read.
//!
//! - [`pe`]: the Authenticode hash of a PE file, and the certificate
//!   table at its end that holds its signatures, which firmware checks
//!   before it starts a program.
//! - [`pkcs7`]: the PKCS #7 signed data an Authenticode signature is, made
//!   with a [`Signer`] and read back.
//! - [`cert`]: X.509 certificates, read.
//! - [`esl`] and [`auth2`]: what the firmware's key variables (PK, KEK, db
//!   and dbx) hold, and the signed writes that change them.
//! - [`key`]: an RSA key held in a file, which signs, and the check of a
//!   signature.
//!
//! It follows Microsoft's "Windows Authenticode Portable Executable
//! Signature Format" and the UEFI specification's chapters on Secure
//! Boot (32.2 to 32.5), and is written from them. Every reader takes
//! bytes from outside (a file on a disk, a firmware variable) and returns
//! a result or an [`Error`], never a panic; the fuzz target
//! `authenticode-parse` holds it to that. The host tests compare what it
//! makes with what `sbverify`, `osslsigncode` and `openssl` read.

#![forbid(unsafe_code)]

pub mod auth2;
pub mod cert;
mod der;
pub mod esl;
pub mod key;
mod oid;
pub mod pe;
pub mod pkcs7;

use std::fmt;

use startup_image::pe::PeError;

/// Why something could not be read, signed or checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Bytes that are not the DER of the structure named.
    Der(&'static str),
    /// A PE file whose headers or sections do not hold together.
    Pe(PeError),
    /// A PE file this crate does not sign or read signatures of, and why.
    Image(&'static str),
    /// A key, or what a signer gave, that cannot be used: the text says why.
    Key(String),
    /// A signature that does not verify, and which one.
    NotVerified(&'static str),
    /// A key variable's signature lists, or a signed write of one, whose
    /// sizes do not hold together; the text says which part.
    Variable(&'static str),
    /// A form this crate does not read: a digest other than SHA-256, a key
    /// other than RSA.
    Unsupported(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Der(what) => write!(f, "{what} is not well-formed DER"),
            Error::Pe(error) => error.fmt(f),
            Error::Image(why) => write!(f, "the program cannot be signed or checked: {why}"),
            Error::Key(why) => f.write_str(why),
            Error::NotVerified(what) => write!(f, "{what} does not verify"),
            Error::Variable(part) => write!(f, "damaged key variable: {part}"),
            Error::Unsupported(what) => write!(f, "{what} is not supported"),
        }
    }
}

impl std::error::Error for Error {}

impl From<PeError> for Error {
    fn from(error: PeError) -> Error {
        Error::Pe(error)
    }
}

/// What makes a signature: a YubiKey through `yubikey-piv.py`, or a key
/// in a file ([`key::KeyFile`]).
pub trait Signer {
    /// The DER of the signing key's certificate.
    fn certificate(&self) -> &[u8];

    /// The RSA PKCS #1 v1.5 signature over the SHA-256 of `message`, as
    /// many bytes as the key's modulus.
    ///
    /// # Errors
    ///
    /// The text of why the key could not sign, for the person signing.
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String>;
}

/// The test keys of `tools/test-keys/secure-boot/`, which the tests sign
/// with as `ob` signs test builds.
#[cfg(test)]
pub(crate) mod fixtures {
    use crate::key::KeyFile;

    pub(crate) const CA: &[u8] = include_bytes!("../../../../tools/test-keys/secure-boot/ca.der");
    pub(crate) const CA_KEY: &[u8] =
        include_bytes!("../../../../tools/test-keys/secure-boot/ca-key.pk8");
    pub(crate) const SIGNING: &[u8] =
        include_bytes!("../../../../tools/test-keys/secure-boot/signing.der");
    pub(crate) const SIGNING_KEY: &[u8] =
        include_bytes!("../../../../tools/test-keys/secure-boot/signing-key.pk8");

    /// The folder of the test keys, for the tools the tests compare with.
    pub(crate) fn folder() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tools/test-keys/secure-boot")
    }

    /// The test signing key, which the test CA certified.
    pub(crate) fn signing() -> KeyFile {
        KeyFile::new(SIGNING_KEY, SIGNING.to_vec()).unwrap()
    }

    /// The test CA's own key.
    pub(crate) fn ca() -> KeyFile {
        KeyFile::new(CA_KEY, CA.to_vec()).unwrap()
    }

    /// Whether the host tool `name` is there. Off CI a test that needs one
    /// passes with a note when it is not; on CI (`GITHUB_ACTIONS`) it fails,
    /// so a missing package cannot turn the suite green untested.
    pub(crate) fn tool(name: &str) -> bool {
        let found = std::process::Command::new(name)
            .arg("--help")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok();
        assert!(found || std::env::var_os("GITHUB_ACTIONS").is_none(), "{name} is not installed");
        if !found {
            eprintln!("{name} is not installed: the comparison with it is left out");
        }
        found
    }

    /// A scratch folder of the test's own, empty.
    pub(crate) fn scratch(test: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("authenticode-{test}-{}", std::process::id()));
        // A folder of this name is only there if a run of the same process
        // id died part way.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
