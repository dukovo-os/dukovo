// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Authenticode hash of a PE file, and the certificate table at its
//! end that holds its signatures, as Microsoft's "Windows Authenticode
//! Portable Executable Signature Format" gives them.
//!
//! The hash covers the file but three parts: the optional header's
//! `CheckSum`, the certificate table's entry among the data directories,
//! and the certificate table. So a signature is added without changing
//! what it signs, and a second beside the first. The `CheckSum` is left as
//! the build made it: firmware does not read it.
//!
//! Only a file whose sections' data follow the headers and each other
//! with no gap is signed or checked here, and only one whose length before
//! its certificate table is a multiple of 8, where the table must start.
//! Every reader of the format then hashes the same bytes (firmware,
//! `sbverify` and `osslsigncode` each walk such a file in their own way),
//! and [`strip`] gives back the unsigned file to the byte, which is how
//! anyone checks that a signed release is the build CI made (ADR 0966).
//! `ob`'s programs are such files: the linker and `ob` lay sections out
//! end to end, in units of the file alignment.

use ring::digest;
use startup_image::pe::{FileLayout, file_layout};

use crate::Error;
use crate::cert::Certificate;
use crate::pkcs7::Signature;

/// The size of a `WIN_CERTIFICATE`'s header: `dwLength`, `wRevision` and
/// `wCertificateType`.
const HEADER: usize = 8;
/// `WIN_CERT_REVISION_2_0`.
const REVISION: u16 = 0x0200;
/// `WIN_CERT_TYPE_PKCS_SIGNED_DATA`: the certificate is a PKCS #7
/// `ContentInfo` holding signed data.
const PKCS_SIGNED_DATA: u16 = 0x0002;
/// Where the certificate table starts, and each entry in it.
const ALIGNMENT: usize = 8;

/// A PE file split at its certificate table.
struct Parts<'a> {
    /// The file up to the certificate table: all of it, when unsigned.
    body: &'a [u8],
    /// The certificate table; empty when the file is unsigned.
    table: &'a [u8],
    /// The offset of the `CheckSum`.
    checksum: usize,
    /// The offset of the certificate table's data directory entry.
    entry: usize,
}

fn parts(image: &[u8]) -> Result<Parts<'_>, Error> {
    let FileLayout { checksum, certificate_entry, certificate_table, size_of_headers, sections } =
        file_layout(image)?;
    let entry = certificate_entry.ok_or(Error::Image("it has no certificate table entry"))?;
    let (offset, size) = (certificate_table.0 as usize, certificate_table.1 as usize);
    let body = match (offset, size) {
        (0, 0) => image.len(),
        (_, 0) | (0, _) => {
            return Err(Error::Image("its certificate table has an offset or a size, not both"));
        }
        _ if offset.checked_add(size) != Some(image.len()) => {
            return Err(Error::Image("its certificate table is not at the file's end"));
        }
        _ => offset,
    };
    if !body.is_multiple_of(ALIGNMENT) {
        return Err(Error::Image("its length before the certificate table is not a multiple of 8"));
    }
    let mut end = size_of_headers;
    for (start, size) in sections {
        if start != end {
            return Err(Error::Image(
                "its sections' data do not follow the headers and each other",
            ));
        }
        end = start + size;
    }
    if end > body {
        return Err(Error::Image("a section's data runs into the certificate table"));
    }
    Ok(Parts { body: &image[..body], table: &image[body..], checksum, entry })
}

/// The Authenticode hash of the PE file `image`, by SHA-256: what its
/// signatures vouch for.
///
/// # Errors
///
/// [`Error::Pe`] for a file whose headers or sections do not hold
/// together, and [`Error::Image`] for one this crate does not hash (see the
/// module's notes).
pub fn image_hash(image: &[u8]) -> Result<[u8; 32], Error> {
    let parts = parts(image)?;
    Ok(hash(&parts))
}

fn hash(parts: &Parts<'_>) -> [u8; 32] {
    // The `CheckSum` comes before the data directories in every PE32+
    // file, at a fixed offset in the optional header; the sections follow
    // the headers end to end, so the rest of the body is the headers'
    // remainder, the sections and whatever data follows them, in the order
    // the format hashes them.
    let body = parts.body;
    let mut context = digest::Context::new(&digest::SHA256);
    context.update(&body[..parts.checksum]);
    context.update(&body[parts.checksum + 4..parts.entry]);
    context.update(&body[parts.entry + 8..]);
    let mut out = [0; 32];
    out.copy_from_slice(context.finish().as_ref());
    out
}

/// The signatures of the PE file `image`: each PKCS #7 `ContentInfo` in its
/// certificate table, in the table's order. Certificates of other types
/// are passed over.
///
/// # Errors
///
/// [`Error::Pe`] and [`Error::Image`] as for [`image_hash`], and
/// [`Error::Image`] when an entry's length runs past the table.
pub fn signatures(image: &[u8]) -> Result<Vec<&[u8]>, Error> {
    let mut rest = parts(image)?.table;
    let mut found = Vec::new();
    while !rest.is_empty() {
        let (Some(length), Some(revision), Some(kind)) = (
            rest.get(..4).map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
            rest.get(4..6).map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]])),
            rest.get(6..8).map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]])),
        ) else {
            return Err(Error::Image("its certificate table ends inside an entry's header"));
        };
        let length = length as usize;
        if length < HEADER || length > rest.len() {
            return Err(Error::Image("an entry of its certificate table runs past the table"));
        }
        if (revision, kind) == (REVISION, PKCS_SIGNED_DATA) {
            found.push(&rest[HEADER..length]);
        }
        // Each entry starts on 8 bytes; the padding of the last may be
        // left out by a signer.
        rest = rest.get(length.next_multiple_of(ALIGNMENT)..).unwrap_or_default();
    }
    Ok(found)
}

/// `image` with the signature `content_info` (a PKCS #7 `ContentInfo`, as
/// [`crate::pkcs7::authenticode`] makes) added at the end of its
/// certificate table, which starts where the unsigned file ends.
///
/// # Errors
///
/// [`Error::Pe`] and [`Error::Image`] as for [`image_hash`], and
/// [`Error::Image`] when the table would be larger than a PE file can say.
pub fn add_signature(image: &[u8], content_info: &[u8]) -> Result<Vec<u8>, Error> {
    let parts = parts(image)?;
    let too_large = Error::Image("its certificate table would be larger than a PE file can say");
    let length = u32::try_from(HEADER + content_info.len()).map_err(|_| too_large.clone())?;
    let mut out = image.to_vec();
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&REVISION.to_le_bytes());
    out.extend_from_slice(&PKCS_SIGNED_DATA.to_le_bytes());
    out.extend_from_slice(content_info);
    out.resize(out.len().next_multiple_of(ALIGNMENT), 0);
    let offset = u32::try_from(parts.body.len()).map_err(|_| too_large.clone())?;
    let size = u32::try_from(out.len() - parts.body.len()).map_err(|_| too_large)?;
    out[parts.entry..parts.entry + 4].copy_from_slice(&offset.to_le_bytes());
    out[parts.entry + 4..parts.entry + 8].copy_from_slice(&size.to_le_bytes());
    Ok(out)
}

/// `image` without its certificate table: the file as it was before it
/// was signed. An unsigned file comes back as it is.
///
/// # Errors
///
/// [`Error::Pe`] and [`Error::Image`] as for [`image_hash`].
pub fn strip(image: &[u8]) -> Result<Vec<u8>, Error> {
    let parts = parts(image)?;
    let mut out = parts.body.to_vec();
    out[parts.entry..parts.entry + 8].fill(0);
    Ok(out)
}

/// Which signature of a file verified, and against what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    /// The signature's place in the certificate table, from 0.
    pub index: usize,
    /// The signer certificate's common name.
    pub signer: Option<String>,
    /// The common name of the trusted certificate it chains to: the
    /// signer's own, or its issuer's.
    pub anchor: Option<String>,
}

/// Checks that a signature of `image` vouches for its hash and is made by
/// a key that `trusted` holds, or that a certificate in `trusted` signed,
/// as firmware checks a program against db.
///
/// # Errors
///
/// [`Error::NotVerified`] when no signature does, [`Error::Pe`] and
/// [`Error::Image`] when the file cannot be read.
pub fn verify(image: &[u8], trusted: &[Certificate<'_>]) -> Result<Verified, Error> {
    let image_hash = image_hash(image)?;
    for (index, content_info) in signatures(image)?.into_iter().enumerate() {
        // Firmware passes over a signature it cannot read or check, and
        // takes the next.
        let Ok(signature) = Signature::parse(content_info) else { continue };
        if signature.image_hash() != image_hash {
            continue;
        }
        let Ok(signer) = signature.verify() else { continue };
        let anchor = trusted
            .iter()
            .find(|anchor| anchor.der() == signer.der() || signer.is_signed_by(anchor));
        if let Some(anchor) = anchor {
            return Ok(Verified {
                index,
                signer: signer.common_name(),
                anchor: anchor.common_name(),
            });
        }
    }
    Err(Error::NotVerified("no signature of the program by a trusted key"))
}

#[cfg(test)]
mod tests;
