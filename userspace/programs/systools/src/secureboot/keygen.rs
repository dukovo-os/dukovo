// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! RSA keys this machine makes (ADR 0967): the machine key that `enroll`
//! writes to PK and then drops, so nobody holds it, and an owner's PK,
//! KEK and db keys of `keys create`. Each is 2048 bits, the size every
//! firmware checks, made by `rsa` from the kernel's random numbers and
//! handed to `ring` as PKCS #8 to sign with.

use authenticode::auth2::Time;
use authenticode::cert::make::{Subject, Use};
use authenticode::key::KeyFile;
use rsa::pkcs8::{EncodePrivateKey, SecretDocument};

/// The size of every key made here, in bits.
pub const BITS: usize = 2048;

/// A new RSA key, as PKCS #8 DER, which is wiped when dropped.
///
/// # Errors
///
/// If the kernel gives no random numbers.
pub fn new_key() -> Result<SecretDocument, String> {
    let key = rsa::PrivateKey::new(&mut getrandom::SysRng, BITS)
        .map_err(|err| format!("making an RSA key: {err}"))?;
    key.to_pkcs8_der().map_err(|err| format!("writing an RSA key: {err}"))
}

/// A key with a certificate for `common_name`, for `usage`, signed by
/// itself, made at `made`.
///
/// # Errors
///
/// If the kernel gives no random numbers, or the name is empty or longer
/// than a certificate's common name may be.
pub fn self_signed(
    pkcs8: &SecretDocument,
    common_name: &str,
    usage: Use,
    made: Time,
) -> Result<KeyFile, String> {
    let mut serial = [0; 16];
    getrandom::fill(&mut serial).map_err(|err| format!("random numbers: {err}"))?;
    let subject = Subject { common_name, serial, made, usage };
    KeyFile::self_signed(pkcs8.as_bytes(), &subject).map_err(|err| err.to_string())
}

/// The common name of the machine key made at `made`.
#[must_use]
pub fn machine_key_name(made: Time) -> String {
    format!("Dukovo machine key {:04}-{:02}-{:02}", made.year, made.month, made.day)
}

/// A new machine key for PK, made at `made`: its private half lives only
/// as long as the [`KeyFile`] does.
///
/// # Errors
///
/// As [`new_key`].
pub fn machine_key(made: Time) -> Result<KeyFile, String> {
    let pkcs8 = new_key()?;
    self_signed(&pkcs8, &machine_key_name(made), Use::Variables, made)
}

#[cfg(test)]
mod tests;
