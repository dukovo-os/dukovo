// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Self-signed certificates for keys a machine makes (ADR 0967): the
//! machine key that `secureboot enroll` writes to PK, and the owner's PK,
//! KEK and db keys of `secureboot keys create`. [`crate::KeyFile::self_signed`]
//! signs one with its own key.
//!
//! Each is X.509 version 3 for one RSA key, signed with SHA-256 by that
//! key: issuer and subject a common name alone, valid from when it was
//! made with no end (`99991231235959Z`, RFC 5280 section 4.1.2.5, since a
//! firmware has no trustworthy clock and a key variable outlives any
//! date), not a CA, for digital signatures alone, and named by key
//! identifiers of the first 160 bits of the SHA-256 of its key (RFC 7093
//! section 2, method 1). A key that signs boot programs also says so in
//! its extended key usage, as Dukovo's signing certificates do.

use ring::digest::{SHA256, digest};

use crate::auth2::Time;
use crate::{Error, der, oid};

/// Longest common name, in characters (RFC 5280's `ub-common-name`).
pub const MAX_COMMON_NAME: usize = 64;

/// `UTCTime`, which a certificate uses for the years 1950 to 2049.
const UTC_TIME: u8 = 0x17;

/// `GeneralizedTime`, which it uses for any other year.
const GENERALIZED_TIME: u8 = 0x18;

/// What the key signs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// Writes of the firmware's key variables: a PK or KEK key.
    Variables,
    /// Boot programs: a db key.
    Programs,
}

/// Who a certificate names and what for.
#[derive(Clone, Copy, Debug)]
pub struct Subject<'a> {
    /// Its common name, 1 to [`MAX_COMMON_NAME`] characters.
    pub common_name: &'a str,
    /// Random bytes for its serial number. The first byte's top bit is
    /// cleared and the next one set, so the number is positive and
    /// written in 16 bytes, as RFC 5280 section 4.1.2.2 asks.
    pub serial: [u8; 16],
    /// When the key was made: the start of the certificate's validity.
    pub made: Time,
    /// What the key signs.
    pub usage: Use,
}

/// The `TBSCertificate` of `subject` for the RSA key of `modulus` and
/// `exponent` (big-endian), signed by that key.
///
/// # Errors
///
/// [`Error::Key`] for a common name that is empty or too long.
pub(crate) fn to_be_signed(
    subject: &Subject<'_>,
    modulus: &[u8],
    exponent: &[u8],
) -> Result<Vec<u8>, Error> {
    let length = subject.common_name.chars().count();
    if !(1..=MAX_COMMON_NAME).contains(&length) {
        return Err(Error::Key(format!(
            "a certificate's common name is 1 to {MAX_COMMON_NAME} characters, not {length}"
        )));
    }
    let mut serial = subject.serial;
    serial[0] = (serial[0] & 0x7f) | 0x40;
    let name = der::sequence(&[&der::set_of(
        der::SET,
        &[&der::sequence(&[
            &der::oid(oid::COMMON_NAME),
            &der::element(der::UTF8_STRING, subject.common_name.as_bytes()),
        ])],
    )]);
    let validity =
        der::sequence(&[&time(subject.made), &der::element(GENERALIZED_TIME, b"99991231235959Z")]);
    let rsa_key = der::sequence(&[&der::unsigned(modulus), &der::unsigned(exponent)]);
    let public_key = der::sequence(&[&der::algorithm(oid::RSA_ENCRYPTION), &bit_string(&rsa_key)]);
    // The key's identifier: the first 160 bits of the SHA-256 of the
    // subjectPublicKey BIT STRING's bits.
    let key_hash = digest(&SHA256, &rsa_key);
    let key_id = &key_hash.as_ref()[..20];
    let mut extensions = vec![
        extension(oid::BASIC_CONSTRAINTS, true, &der::sequence(&[])),
        // digitalSignature, bit 0, alone: seven unused bits.
        extension(oid::KEY_USAGE, true, &der::element(der::BIT_STRING, &[7, 0x80])),
        extension(oid::SUBJECT_KEY_ID, false, &der::octet_string(key_id)),
        extension(
            oid::AUTHORITY_KEY_ID,
            false,
            &der::sequence(&[&der::element(der::context_primitive(0), key_id)]),
        ),
    ];
    if subject.usage == Use::Programs {
        extensions.push(extension(
            oid::EXTENDED_KEY_USAGE,
            false,
            &der::sequence(&[&der::oid(oid::CODE_SIGNING)]),
        ));
    }
    let extensions: Vec<&[u8]> = extensions.iter().map(Vec::as_slice).collect();
    Ok(der::sequence(&[
        // Version 3, which is written 2.
        &der::element(der::context(0), &der::unsigned(&[2])),
        &der::unsigned(&serial),
        &der::algorithm(oid::SHA256_WITH_RSA),
        &name,
        &validity,
        &name,
        &public_key,
        &der::element(der::context(3), &der::sequence(&extensions)),
    ]))
}

/// The certificate of `to_be_signed` with `signature`, its signer's
/// PKCS #1 v1.5 signature over it with SHA-256.
pub(crate) fn certificate(to_be_signed: &[u8], signature: &[u8]) -> Vec<u8> {
    der::sequence(&[to_be_signed, &der::algorithm(oid::SHA256_WITH_RSA), &bit_string(signature)])
}

/// A `BIT STRING` of whole bytes.
fn bit_string(bytes: &[u8]) -> Vec<u8> {
    der::element(der::BIT_STRING, &[&[0], bytes].concat())
}

/// An `Extension` of `id` whose value is the DER `value`. `critical` is
/// written only when true, as DER leaves out a default.
fn extension(id: &[u8], critical: bool, value: &[u8]) -> Vec<u8> {
    let flag = if critical { der::element(der::BOOLEAN, &[0xff]) } else { Vec::new() };
    der::sequence(&[&der::oid(id), &flag, &der::octet_string(value)])
}

/// `time` as a certificate writes it: `UTCTime` for 1950 to 2049,
/// `GeneralizedTime` otherwise.
fn time(time: Time) -> Vec<u8> {
    let rest = format!(
        "{:02}{:02}{:02}{:02}{:02}Z",
        time.month, time.day, time.hour, time.minute, time.second
    );
    if (1950..2050).contains(&time.year) {
        der::element(UTC_TIME, format!("{:02}{rest}", time.year % 100).as_bytes())
    } else {
        der::element(GENERALIZED_TIME, format!("{:04}{rest}", time.year).as_bytes())
    }
}

#[cfg(test)]
mod tests;
