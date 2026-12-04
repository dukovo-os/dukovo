// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! PKCS #7 signed data (RFC 2315) as Authenticode has it: what a PE
//! file's certificate table holds, made by [`authenticode`] and read by
//! [`Signature::parse`].
//!
//! The content signed is an `SpcIndirectDataContent`, which names the
//! file's Authenticode hash ([`crate::pe::image_hash`]). The signer signs
//! three attributes, the content's type, its digest and an empty
//! `SpcSpOpusInfo`; the digest is over the content's DER less its own tag
//! and length, which is how Authenticode differs from plain PKCS #7.
//! Firmware checks the signer's certificate against db and nothing else
//! of it, so no time stamp is asked for: a time stamp authority would be a
//! server every release depends on.
//!
//! Every signature made here is checked against the signer's certificate
//! before it is returned, so a YubiKey that signs with another key, or a
//! helper that prints something else, never yields a signed file.

use ring::digest;

use crate::cert::Certificate;
use crate::der::{self, Reader};
use crate::{Error, Signer, key, oid};

/// What `SpcPeImageData` names as the file signed, as Microsoft's own
/// signing tool writes it: the text `<<<Obsolete>>>`, read by no one.
const OBSOLETE: &str = "<<<Obsolete>>>";

/// The signed data of an Authenticode signature over the file whose
/// Authenticode hash is `image_hash`, by `signer`, as a `ContentInfo`:
/// what [`crate::pe::add_signature`] adds to the file. `chain` holds the
/// DER of certificates to carry beside the signer's, such as the CA's,
/// for a reader that has only the CA's name.
///
/// # Errors
///
/// [`Error::Der`] or [`Error::Unsupported`] when the signer's certificate
/// is not one with an RSA key, [`Error::Key`] when the signer cannot sign
/// or gives a signature of the wrong length, and [`Error::NotVerified`]
/// when its signature is not its certificate's key's.
pub fn authenticode(
    image_hash: &[u8; 32],
    signer: &dyn Signer,
    chain: &[&[u8]],
) -> Result<Vec<u8>, Error> {
    let certificate = Certificate::parse(signer.certificate())?;
    let indirect = indirect_data(image_hash);
    // The digest is over the content of the SEQUENCE alone.
    let content = der::one(&indirect, der::SEQUENCE, "the signed content")?.content;
    let attributes = der::set_of(
        der::SET,
        &[
            &attribute(oid::CONTENT_TYPE, &der::oid(oid::SPC_INDIRECT_DATA)),
            &attribute(oid::SPC_SP_OPUS_INFO, &der::sequence(&[])),
            &attribute(oid::MESSAGE_DIGEST, &der::octet_string(sha256(content).as_ref())),
        ],
    );
    let signature = sign_checked(signer, &certificate, &attributes)?;
    // In the signer's information the attributes are tagged [0] IMPLICIT
    // in place of the SET they are signed as.
    let mut tagged = attributes;
    tagged[0] = der::context(0);
    let signer_info = signer_info(&certificate, Some(&tagged), &signature);
    let encapsulated = der::sequence(&[
        &der::oid(oid::SPC_INDIRECT_DATA),
        &der::element(der::context(0), &indirect),
    ]);
    let signed_data = signed_data(&encapsulated, signer.certificate(), chain, &signer_info);
    Ok(der::sequence(&[&der::oid(oid::SIGNED_DATA), &der::element(der::context(0), &signed_data)]))
}

/// The `SpcIndirectDataContent` that names a PE file's hash.
fn indirect_data(image_hash: &[u8; 32]) -> Vec<u8> {
    let name: Vec<u8> = OBSOLETE.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let file = der::element(
        der::context(0),
        &der::element(der::context(2), &der::element(der::context_primitive(0), &name)),
    );
    // The flags, a BIT STRING with no bits set.
    let flags = [der::BIT_STRING, 1, 0];
    let pe_image_data = der::sequence(&[&flags, &file]);
    let data = der::sequence(&[&der::oid(oid::SPC_PE_IMAGE_DATA), &pe_image_data]);
    let digest_info =
        der::sequence(&[&der::algorithm(oid::SHA256), &der::octet_string(image_hash)]);
    der::sequence(&[&data, &digest_info])
}

/// A signed attribute of one value.
fn attribute(kind: &[u8], value: &[u8]) -> Vec<u8> {
    der::sequence(&[&der::oid(kind), &der::set_of(der::SET, &[value])])
}

fn sha256(bytes: &[u8]) -> digest::Digest {
    digest::digest(&digest::SHA256, bytes)
}

/// `signer`'s signature over `message`, checked against `certificate`.
pub(crate) fn sign_checked(
    signer: &dyn Signer,
    certificate: &Certificate<'_>,
    message: &[u8],
) -> Result<Vec<u8>, Error> {
    let key = certificate.rsa_key().ok_or(Error::Unsupported("a signing key other than RSA"))?;
    let signature = signer.sign(message).map_err(Error::Key)?;
    if signature.len() != key.modulus.len() {
        return Err(Error::Key(format!(
            "the signer gave a signature of {} bytes, where its key's are {}",
            signature.len(),
            key.modulus.len()
        )));
    }
    key::verify(&key, message, &signature)
        .map_err(|_| Error::NotVerified("the signature the signer made, with its certificate"))?;
    Ok(signature)
}

/// A `SignerInfo` of `certificate`'s key: with `attributes` (tagged
/// [0]) when what was signed is them, without for a signature over the
/// content itself.
pub(crate) fn signer_info(
    certificate: &Certificate<'_>,
    attributes: Option<&[u8]>,
    signature: &[u8],
) -> Vec<u8> {
    let issuer_and_serial =
        der::sequence(&[certificate.issuer(), &der::element(der::INTEGER, certificate.serial())]);
    der::sequence(&[
        &der::unsigned(&[1]),
        &issuer_and_serial,
        &der::algorithm(oid::SHA256),
        attributes.unwrap_or_default(),
        &der::algorithm(oid::RSA_ENCRYPTION),
        &der::octet_string(signature),
    ])
}

/// A `SignedData` of version 1 over SHA-256, holding `encapsulated` (the
/// `ContentInfo` of what was signed), the certificates `signer` and
/// `chain`, and `signer_info`.
pub(crate) fn signed_data(
    encapsulated: &[u8],
    signer: &[u8],
    chain: &[&[u8]],
    signer_info: &[u8],
) -> Vec<u8> {
    let certificates: Vec<&[u8]> = std::iter::once(signer).chain(chain.iter().copied()).collect();
    der::sequence(&[
        &der::unsigned(&[1]),
        &der::set_of(der::SET, &[&der::algorithm(oid::SHA256)]),
        encapsulated,
        &der::set_of(der::context(0), &certificates),
        &der::set_of(der::SET, &[signer_info]),
    ])
}

/// An Authenticode signature, read from its `ContentInfo`, which it
/// borrows.
#[derive(Clone, Debug)]
pub struct Signature<'a> {
    image_hash: [u8; 32],
    certificates: Vec<Certificate<'a>>,
    issuer: &'a [u8],
    serial: &'a [u8],
    /// The signed attributes as they were signed: tagged as a SET.
    signed_attributes: Vec<u8>,
    message_digest: &'a [u8],
    indirect_content: &'a [u8],
    signature: &'a [u8],
}

const WHAT: &str = "an Authenticode signature";

impl<'a> Signature<'a> {
    /// Reads the signature whose `ContentInfo` is `content_info`, all of it.
    ///
    /// # Errors
    ///
    /// [`Error::Der`] when it is not an Authenticode signature in DER, and
    /// [`Error::Unsupported`] when its hash is not SHA-256.
    pub fn parse(content_info: &'a [u8]) -> Result<Signature<'a>, Error> {
        let mut info = Reader::new(der::one(content_info, der::SEQUENCE, WHAT)?.content, WHAT);
        if info.oid()? != oid::SIGNED_DATA {
            return Err(Error::Der(WHAT));
        }
        let signed = der::one(info.read(der::context(0))?.content, der::SEQUENCE, WHAT)?;
        info.finish()?;

        let mut fields = Reader::new(signed.content, WHAT);
        fields.integer()?;
        fields.read(der::SET)?;
        let mut encapsulated = fields.inside(der::SEQUENCE)?;
        if encapsulated.oid()? != oid::SPC_INDIRECT_DATA {
            return Err(Error::Der(WHAT));
        }
        let indirect = der::one(encapsulated.read(der::context(0))?.content, der::SEQUENCE, WHAT)?;
        encapsulated.finish()?;
        let image_hash = image_hash_of(indirect.content)?;
        let mut certificates = Vec::new();
        if let Some(list) = fields.optional(der::context(0))? {
            let mut list = Reader::new(list.content, WHAT);
            while !list.is_empty() {
                certificates.push(Certificate::parse(list.read(der::SEQUENCE)?.whole)?);
            }
        }
        fields.optional(der::context(1))?;
        // Authenticode has one signer; a second signature of the same file
        // is an entry of its own in the certificate table.
        let mut signers = fields.inside(der::SET)?;
        let signer = signers.read(der::SEQUENCE)?;
        fields.finish()?;
        let SignerFields { issuer, serial, attributes, signature } =
            read_signer_info(signer.content)?;
        let message_digest = message_digest(attributes.content)?;
        let mut signed_attributes = attributes.whole.to_vec();
        signed_attributes[0] = der::SET;
        Ok(Signature {
            image_hash,
            certificates,
            issuer,
            serial,
            signed_attributes,
            message_digest,
            indirect_content: indirect.content,
            signature,
        })
    }

    /// The Authenticode hash of the file the signature vouches for.
    #[must_use]
    pub fn image_hash(&self) -> [u8; 32] {
        self.image_hash
    }

    /// The certificates the signature carries.
    #[must_use]
    pub fn certificates(&self) -> &[Certificate<'a>] {
        &self.certificates
    }

    /// The certificate of the signer, if the signature carries it.
    #[must_use]
    pub fn signer(&self) -> Option<&Certificate<'a>> {
        self.certificates.iter().find(|certificate| {
            certificate.issuer() == self.issuer && certificate.serial() == self.serial
        })
    }

    /// Checks that the signature is its signer's: the signed digest is the
    /// content's, and the signer's key made the signature over the signed
    /// attributes. Whether the signer is trusted is the caller's question.
    ///
    /// # Errors
    ///
    /// [`Error::NotVerified`] when the signature carries no certificate of
    /// its signer, or does not verify against it.
    pub fn verify(&self) -> Result<&Certificate<'a>, Error> {
        let signer =
            self.signer().ok_or(Error::NotVerified("a signature with no signer's certificate"))?;
        if sha256(self.indirect_content).as_ref() != self.message_digest {
            return Err(Error::NotVerified("the signed digest of the signature's content"));
        }
        let key = signer.rsa_key().ok_or(Error::Unsupported("a signing key other than RSA"))?;
        key::verify(&key, &self.signed_attributes, self.signature)?;
        Ok(signer)
    }
}

/// The SHA-256 hash an `SpcIndirectDataContent`'s content names.
fn image_hash_of(indirect: &[u8]) -> Result<[u8; 32], Error> {
    let mut fields = Reader::new(indirect, WHAT);
    fields.read(der::SEQUENCE)?;
    let mut digest_info = fields.inside(der::SEQUENCE)?;
    fields.finish()?;
    let mut algorithm = digest_info.inside(der::SEQUENCE)?;
    if algorithm.oid()? != oid::SHA256 {
        return Err(Error::Unsupported("an Authenticode signature over a hash other than SHA-256"));
    }
    let hash = digest_info.read(der::OCTET_STRING)?.content;
    digest_info.finish()?;
    hash.try_into().map_err(|_| Error::Der(WHAT))
}

/// What a `SignerInfo` holds that a check reads.
struct SignerFields<'a> {
    /// The DER of the signer's issuer name.
    issuer: &'a [u8],
    /// The signer's serial number.
    serial: &'a [u8],
    /// The signed attributes, tagged `[0]`.
    attributes: der::Element<'a>,
    /// The RSA signature.
    signature: &'a [u8],
}

/// A `SignerInfo`'s issuer name, serial number, signed attributes and
/// signature.
fn read_signer_info(info: &[u8]) -> Result<SignerFields<'_>, Error> {
    let mut fields = Reader::new(info, WHAT);
    fields.integer()?;
    let mut issuer_and_serial = fields.inside(der::SEQUENCE)?;
    let issuer = issuer_and_serial.read(der::SEQUENCE)?.whole;
    let serial = issuer_and_serial.read(der::INTEGER)?.content;
    issuer_and_serial.finish()?;
    let mut digest = fields.inside(der::SEQUENCE)?;
    if digest.oid()? != oid::SHA256 {
        return Err(Error::Unsupported("a signer's digest other than SHA-256"));
    }
    let attributes = fields.read(der::context(0))?;
    let mut algorithm = fields.inside(der::SEQUENCE)?;
    let kind = algorithm.oid()?;
    if kind != oid::RSA_ENCRYPTION && kind != oid::SHA256_WITH_RSA {
        return Err(Error::Unsupported("a signature other than RSA's"));
    }
    let signature = fields.read(der::OCTET_STRING)?.content;
    // Unsigned attributes (a time stamp, a second signature) follow, and
    // are not read.
    fields.optional(der::context(1))?;
    fields.finish()?;
    Ok(SignerFields { issuer, serial, attributes, signature })
}

/// The digest the signed attributes hold, and a check that they say the
/// content is Authenticode's.
fn message_digest(attributes: &[u8]) -> Result<&[u8], Error> {
    let mut list = Reader::new(attributes, WHAT);
    let (mut digest, mut content_type) = (None, None);
    while !list.is_empty() {
        let mut attribute = list.inside(der::SEQUENCE)?;
        let kind = attribute.oid()?;
        let mut values = attribute.inside(der::SET)?;
        attribute.finish()?;
        if kind == oid::MESSAGE_DIGEST {
            digest = Some(values.read(der::OCTET_STRING)?.content);
            values.finish()?;
        } else if kind == oid::CONTENT_TYPE {
            content_type = Some(values.oid()?);
            values.finish()?;
        }
    }
    if content_type != Some(oid::SPC_INDIRECT_DATA) {
        return Err(Error::Der(WHAT));
    }
    digest.ok_or(Error::Der(WHAT))
}

#[cfg(test)]
mod tests;
