// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! RSA keys in files and the check of a signature. A [`KeyFile`] signs as
//! `ob` signs a build that is not the project's release, with the test key
//! in `tools/test-keys/secure-boot/`, and as `secureboot`(8) signs with a
//! machine owner's own key or the machine key it makes, whose certificate
//! [`KeyFile::self_signed`] makes; [`verify`] checks a PKCS #1 v1.5
//! signature over SHA-256, the only kind Secure Boot's firmware is sure to
//! check.

use ring::rand::SystemRandom;
use ring::signature::RsaPublicKeyComponents;
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, RSA_PKCS1_SHA256, RsaKeyPair};

use crate::cert::make::{self, Subject};
use crate::cert::{Certificate, RsaPublicKey};
use crate::{Error, Signer};

/// An RSA private key and its certificate, which sign.
#[derive(Debug)]
pub struct KeyFile {
    pair: RsaKeyPair,
    certificate: Vec<u8>,
}

impl KeyFile {
    /// The key whose PKCS #8 DER is `pkcs8`, with `certificate`, the DER
    /// of its certificate.
    ///
    /// # Errors
    ///
    /// [`Error::Key`] when `pkcs8` is not an RSA key of 2048 bits or more,
    /// or `certificate` is not this key's.
    pub fn new(pkcs8: &[u8], certificate: Vec<u8>) -> Result<KeyFile, Error> {
        let pair = pair(pkcs8)?;
        let public: RsaPublicKeyComponents<Vec<u8>> = pair.public().into();
        let matches = Certificate::parse(&certificate)?
            .rsa_key()
            .is_some_and(|key| key.modulus == public.n && key.exponent == public.e);
        if !matches {
            return Err(Error::Key("the certificate is not the key file's".into()));
        }
        Ok(KeyFile { pair, certificate })
    }

    /// The key whose PKCS #8 DER is `pkcs8`, with a new certificate for
    /// `subject` that the key signs itself ([`make`]).
    ///
    /// # Errors
    ///
    /// [`Error::Key`] when `pkcs8` is not an RSA key of 2048 bits or more,
    /// the common name is empty or too long, or the key does not sign.
    pub fn self_signed(pkcs8: &[u8], subject: &Subject<'_>) -> Result<KeyFile, Error> {
        let pair = pair(pkcs8)?;
        let public: RsaPublicKeyComponents<Vec<u8>> = pair.public().into();
        let to_be_signed = make::to_be_signed(subject, &public.n, &public.e)?;
        let signature = sign(&pair, &to_be_signed).map_err(Error::Key)?;
        Ok(KeyFile { pair, certificate: make::certificate(&to_be_signed, &signature) })
    }
}

impl Signer for KeyFile {
    fn certificate(&self) -> &[u8] {
        &self.certificate
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        sign(&self.pair, message)
    }
}

/// The RSA key of the PKCS #8 DER `pkcs8`.
fn pair(pkcs8: &[u8]) -> Result<RsaKeyPair, Error> {
    RsaKeyPair::from_pkcs8(pkcs8)
        .map_err(|why| Error::Key(format!("the key file is not an RSA key ring takes: {why}")))
}

/// `pair`'s PKCS #1 v1.5 signature over the SHA-256 of `message`.
fn sign(pair: &RsaKeyPair, message: &[u8]) -> Result<Vec<u8>, String> {
    let mut signature = vec![0; pair.public().modulus_len()];
    // PKCS #1 v1.5 is deterministic; ring takes randomness to blind the
    // private key's operation, not to change the signature.
    pair.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), message, &mut signature)
        .map_err(|_| "the key could not sign".to_string())?;
    Ok(signature)
}

/// Checks that `signature` is `key`'s PKCS #1 v1.5 signature over the
/// SHA-256 of `message`.
///
/// # Errors
///
/// [`Error::NotVerified`] when it is not, or the key is smaller than 2048
/// bits.
pub fn verify(key: &RsaPublicKey<'_>, message: &[u8], signature: &[u8]) -> Result<(), Error> {
    RsaPublicKeyComponents { n: key.modulus, e: key.exponent }
        .verify(&RSA_PKCS1_2048_8192_SHA256, message, signature)
        .map_err(|_| Error::NotVerified("an RSA signature"))
}
