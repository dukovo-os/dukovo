// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! X.509 certificates, read (RFC 5280): a signer's certificate, Dukovo's
//! Secure Boot CA, and the certificates the firmware's db and KEK hold,
//! which `secureboot status` names. A certificate is read as far as
//! Secure Boot uses it: its names, its RSA key, the extensions that say
//! what the key may do, and its own signature, which
//! [`Certificate::is_signed_by`] checks. Its validity dates are not read:
//! firmware does not look at them, and a release signed today must start
//! in twenty years.

use crate::der::{self, Reader};
use crate::{Error, key, oid};

pub mod make;

/// An RSA public key: its modulus and public exponent, each a big-endian
/// number with no leading zero byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RsaPublicKey<'a> {
    /// The modulus, `n`.
    pub modulus: &'a [u8],
    /// The public exponent, `e`.
    pub exponent: &'a [u8],
}

impl RsaPublicKey<'_> {
    /// The key's size in bits: 2048 for the keys Dukovo makes.
    #[must_use]
    pub fn bits(&self) -> usize {
        self.modulus
            .first()
            .map_or(0, |&top| (self.modulus.len() - 1) * 8 + (8 - top.leading_zeros() as usize))
    }
}

/// What the key usage extension allows, of what Secure Boot's keys use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyUsage {
    /// `digitalSignature`: the key signs programs and data.
    pub digital_signature: bool,
    /// `keyCertSign`: the key signs certificates.
    pub key_cert_sign: bool,
}

/// A certificate, read from its DER, which it borrows.
#[derive(Clone, Debug)]
pub struct Certificate<'a> {
    der: &'a [u8],
    tbs: &'a [u8],
    serial: &'a [u8],
    issuer: &'a [u8],
    subject: &'a [u8],
    rsa_key: Option<RsaPublicKey<'a>>,
    signature_algorithm: &'a [u8],
    signature: &'a [u8],
    subject_key_id: Option<&'a [u8]>,
    authority_key_id: Option<&'a [u8]>,
    is_ca: bool,
    key_usage: Option<KeyUsage>,
    signs_code: bool,
}

const WHAT: &str = "a certificate";

impl<'a> Certificate<'a> {
    /// Reads the certificate whose DER is `der`, all of it.
    ///
    /// # Errors
    ///
    /// [`Error::Der`] when `der` is not one certificate in DER.
    pub fn parse(der: &'a [u8]) -> Result<Certificate<'a>, Error> {
        let whole = der::one(der, der::SEQUENCE, WHAT)?;
        let mut parts = Reader::new(whole.content, WHAT);
        let tbs = parts.read(der::SEQUENCE)?;
        let mut algorithm = parts.inside(der::SEQUENCE)?;
        let signature_algorithm = algorithm.oid()?;
        let signature = bit_string(parts.read(der::BIT_STRING)?.content)?;
        parts.finish()?;

        let mut fields = Reader::new(tbs.content, WHAT);
        fields.optional(der::context(0))?;
        // A serial number is kept as it is written, even in a form longer
        // than it needs, because a signature names its signer by those
        // bytes.
        let serial = fields.read(der::INTEGER)?.content;
        fields.read(der::SEQUENCE)?;
        let issuer = fields.read(der::SEQUENCE)?.whole;
        fields.read(der::SEQUENCE)?;
        let subject = fields.read(der::SEQUENCE)?.whole;
        let rsa_key = public_key(fields.read(der::SEQUENCE)?.content)?;
        fields.optional(der::context_primitive(1))?;
        fields.optional(der::context_primitive(2))?;
        let mut certificate = Certificate {
            der: whole.whole,
            tbs: tbs.whole,
            serial,
            issuer,
            subject,
            rsa_key,
            signature_algorithm,
            signature,
            subject_key_id: None,
            authority_key_id: None,
            is_ca: false,
            key_usage: None,
            signs_code: false,
        };
        if let Some(extensions) = fields.optional(der::context(3))? {
            let mut list =
                Reader::new(der::one(extensions.content, der::SEQUENCE, WHAT)?.content, WHAT);
            while !list.is_empty() {
                certificate.read_extension(&mut list.inside(der::SEQUENCE)?)?;
            }
        }
        fields.finish()?;
        Ok(certificate)
    }

    /// Reads one extension into the certificate, if it is one Secure Boot
    /// uses; others are passed over.
    fn read_extension(&mut self, extension: &mut Reader<'a>) -> Result<(), Error> {
        let id = extension.oid()?;
        extension.optional(der::BOOLEAN)?;
        let value = extension.read(der::OCTET_STRING)?.content;
        extension.finish()?;
        match id {
            id if id == oid::SUBJECT_KEY_ID => {
                self.subject_key_id = Some(der::one(value, der::OCTET_STRING, WHAT)?.content);
            }
            id if id == oid::AUTHORITY_KEY_ID => {
                let mut fields = Reader::new(der::one(value, der::SEQUENCE, WHAT)?.content, WHAT);
                self.authority_key_id =
                    fields.optional(der::context_primitive(0))?.map(|key_id| key_id.content);
            }
            id if id == oid::BASIC_CONSTRAINTS => {
                let mut fields = Reader::new(der::one(value, der::SEQUENCE, WHAT)?.content, WHAT);
                self.is_ca = fields
                    .optional(der::BOOLEAN)?
                    .is_some_and(|flag| flag.content.first().is_some_and(|&byte| byte != 0));
            }
            id if id == oid::KEY_USAGE => {
                let bits = bit_string(der::one(value, der::BIT_STRING, WHAT)?.content)?;
                let first = bits.first().copied().unwrap_or(0);
                self.key_usage = Some(KeyUsage {
                    digital_signature: first & 0x80 != 0,
                    key_cert_sign: first & 0x04 != 0,
                });
            }
            id if id == oid::EXTENDED_KEY_USAGE => {
                let mut usages = Reader::new(der::one(value, der::SEQUENCE, WHAT)?.content, WHAT);
                while !usages.is_empty() {
                    self.signs_code |= usages.oid()? == oid::CODE_SIGNING;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The certificate's DER, all of it.
    #[must_use]
    pub fn der(&self) -> &'a [u8] {
        self.der
    }

    /// The serial number, as its `INTEGER` holds it.
    #[must_use]
    pub fn serial(&self) -> &'a [u8] {
        self.serial
    }

    /// The DER of the issuer's name.
    #[must_use]
    pub fn issuer(&self) -> &'a [u8] {
        self.issuer
    }

    /// The DER of the subject's name.
    #[must_use]
    pub fn subject(&self) -> &'a [u8] {
        self.subject
    }

    /// The subject's RSA key; `None` for a key of another kind.
    #[must_use]
    pub fn rsa_key(&self) -> Option<RsaPublicKey<'a>> {
        self.rsa_key
    }

    /// The subject key identifier, if the certificate has one.
    #[must_use]
    pub fn subject_key_id(&self) -> Option<&'a [u8]> {
        self.subject_key_id
    }

    /// The key identifier of the issuer's key, if the certificate names
    /// it.
    #[must_use]
    pub fn authority_key_id(&self) -> Option<&'a [u8]> {
        self.authority_key_id
    }

    /// Whether the basic constraints say the subject is a CA.
    #[must_use]
    pub fn is_ca(&self) -> bool {
        self.is_ca
    }

    /// The key usage extension; `None` when the certificate has none,
    /// which leaves every use open.
    #[must_use]
    pub fn key_usage(&self) -> Option<KeyUsage> {
        self.key_usage
    }

    /// Whether the extended key usage extension names code signing.
    #[must_use]
    pub fn signs_code(&self) -> bool {
        self.signs_code
    }

    /// The subject's common name, for messages: the last one its name has,
    /// which is the most specific. `None` when it has none in a string
    /// form this crate reads.
    #[must_use]
    pub fn common_name(&self) -> Option<String> {
        let mut name = None;
        let mut relative_names = Reader::new(self.subject, WHAT).inside(der::SEQUENCE).ok()?;
        while !relative_names.is_empty() {
            let mut attributes = relative_names.inside(der::SET).ok()?;
            while !attributes.is_empty() {
                let mut attribute = attributes.inside(der::SEQUENCE).ok()?;
                if attribute.oid().ok()? == oid::COMMON_NAME {
                    name = text(attribute.any().ok()?).or(name);
                }
            }
        }
        name
    }

    /// Whether `issuer` signed this certificate: its name is this one's
    /// issuer, and its RSA key verifies this one's SHA-256 signature.
    #[must_use]
    pub fn is_signed_by(&self, issuer: &Certificate<'_>) -> bool {
        self.issuer == issuer.subject
            && self.signature_algorithm == oid::SHA256_WITH_RSA
            && issuer.rsa_key.is_some_and(|key| key::verify(&key, self.tbs, self.signature).is_ok())
    }
}

/// The bits of a `BIT STRING`'s content, which must have no unused bits at
/// its end but in its last byte.
fn bit_string(content: &[u8]) -> Result<&[u8], Error> {
    match content {
        [unused, bits @ ..] if *unused < 8 && (!bits.is_empty() || *unused == 0) => Ok(bits),
        _ => Err(Error::Der(WHAT)),
    }
}

/// The RSA key of a `SubjectPublicKeyInfo`'s content; `None` for a key of
/// another kind.
fn public_key<'a>(info: &'a [u8]) -> Result<Option<RsaPublicKey<'a>>, Error> {
    let mut info = Reader::new(info, WHAT);
    let mut algorithm = info.inside(der::SEQUENCE)?;
    let kind = algorithm.oid()?;
    let key = bit_string(info.read(der::BIT_STRING)?.content)?;
    info.finish()?;
    if kind != oid::RSA_ENCRYPTION {
        return Ok(None);
    }
    let mut numbers = Reader::new(der::one(key, der::SEQUENCE, WHAT)?.content, WHAT);
    let (modulus, exponent) = (numbers.integer()?, numbers.integer()?);
    numbers.finish()?;
    let positive = |number: &'a [u8]| match number {
        [0, rest @ ..] => Ok(rest),
        [top, ..] if top & 0x80 == 0 => Ok(number),
        _ => Err(Error::Der(WHAT)),
    };
    Ok(Some(RsaPublicKey { modulus: positive(modulus)?, exponent: positive(exponent)? }))
}

/// The text of a name's attribute value, in the string forms
/// certificates use; `None` for any other.
fn text(value: der::Element<'_>) -> Option<String> {
    match value.tag {
        der::UTF8_STRING | der::PRINTABLE_STRING | der::IA5_STRING => {
            String::from_utf8(value.content.to_vec()).ok()
        }
        der::BMP_STRING => {
            let (pairs, rest) = value.content.as_chunks::<2>();
            if !rest.is_empty() {
                return None;
            }
            let units: Vec<u16> = pairs.iter().map(|&pair| u16::from_be_bytes(pair)).collect();
            String::from_utf16(&units).ok()
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
