// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The signature lists of the firmware's key variables (UEFI 2.10,
//! section 32.4.1): PK, KEK, db and dbx each hold a run of
//! `EFI_SIGNATURE_LIST`s, and each list holds entries of one type and one
//! size, each with the GUID of its owner. Secure Boot's lists hold X.509
//! certificates ([`CERT_X509`], one to a list, since certificates differ
//! in size) or SHA-256 hashes of programs ([`CERT_SHA256`], the bulk of
//! dbx). Lists of other types are read and kept, and named by their GUID.

use std::fmt;

use crate::Error;

/// A GUID, as its bytes lie in memory on x86-64 (`EFI_GUID`): its first
/// three fields little-endian.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    /// The GUID whose text form is `a-b-c-d0d1-d2d3d4d5d6d7`.
    #[must_use]
    pub const fn from_fields(a: u32, b: u16, c: u16, d: [u8; 8]) -> Guid {
        let [a0, a1, a2, a3] = a.to_le_bytes();
        let [b0, b1] = b.to_le_bytes();
        let [c0, c1] = c.to_le_bytes();
        Guid([a0, a1, a2, a3, b0, b1, c0, c1, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]])
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = &self.0;
        write!(
            f,
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            u16::from_le_bytes([b[4], b[5]]),
            u16::from_le_bytes([b[6], b[7]]),
            b[8],
            b[9],
            b[10],
            b[11],
            b[12],
            b[13],
            b[14],
            b[15]
        )
    }
}

/// `EFI_CERT_X509_GUID`: entries that are DER X.509 certificates.
pub const CERT_X509: Guid = Guid::from_fields(
    0xa5c0_59a1,
    0x94e4,
    0x4aa7,
    [0x87, 0xb5, 0xab, 0x15, 0x5c, 0x2b, 0xf0, 0x72],
);

/// `EFI_CERT_SHA256_GUID`: entries that are SHA-256 hashes, of programs
/// (their Authenticode hash) in db and dbx.
pub const CERT_SHA256: Guid = Guid::from_fields(
    0xc1c4_1626,
    0x504c,
    0x4092,
    [0xac, 0xa9, 0x41, 0xf9, 0x36, 0x93, 0x43, 0x28],
);

/// The size of an `EFI_SIGNATURE_LIST`'s fixed fields: the type's GUID,
/// `SignatureListSize`, `SignatureHeaderSize` and `SignatureSize`.
const LIST_HEADER: usize = 28;
/// The size of an entry's owner GUID, which comes before its data.
const OWNER: usize = 16;

/// An entry of a list: its owner and its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    /// The GUID of who added the entry: Microsoft's, Dukovo's, the
    /// owner's.
    pub owner: Guid,
    /// A certificate's DER, or a hash.
    pub data: &'a [u8],
}

/// One `EFI_SIGNATURE_LIST`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List<'a> {
    /// The type of every entry: [`CERT_X509`], [`CERT_SHA256`] or another.
    pub kind: Guid,
    /// The entries, in their order.
    pub entries: Vec<Entry<'a>>,
}

/// The lists of the key variable whose contents are `variable`.
///
/// # Errors
///
/// [`Error::Variable`] when a list's sizes run past the variable or do
/// not divide into whole entries.
pub fn parse(variable: &[u8]) -> Result<Vec<List<'_>>, Error> {
    let mut lists = Vec::new();
    let mut rest = variable;
    while !rest.is_empty() {
        let header =
            rest.get(..LIST_HEADER).ok_or(Error::Variable("a list's header is cut short"))?;
        let mut kind = [0; 16];
        kind.copy_from_slice(&header[..16]);
        let word = |at: usize| {
            u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
                as usize
        };
        let (list_size, header_size, entry_size) = (word(16), word(20), word(24));
        let list = rest.get(..list_size).ok_or(Error::Variable("a list runs past the variable"))?;
        let entries = list
            .get(LIST_HEADER..)
            .and_then(|body| body.get(header_size..))
            .ok_or(Error::Variable("a list is smaller than its headers"))?;
        if entry_size < OWNER || !entries.len().is_multiple_of(entry_size) {
            return Err(Error::Variable("a list's entries are not whole entries of its size"));
        }
        let entries = entries
            .chunks_exact(entry_size)
            .map(|entry| {
                let mut owner = [0; 16];
                owner.copy_from_slice(&entry[..OWNER]);
                Entry { owner: Guid(owner), data: &entry[OWNER..] }
            })
            .collect();
        lists.push(List { kind: Guid(kind), entries });
        rest = &rest[list_size..];
    }
    Ok(lists)
}

/// One `EFI_SIGNATURE_LIST` of type `kind` holding `entries`, which must
/// all have data of one size.
///
/// # Errors
///
/// [`Error::Variable`] when there are no entries, their sizes differ, or
/// the list would be larger than its size field holds.
pub fn write(kind: Guid, entries: &[Entry<'_>]) -> Result<Vec<u8>, Error> {
    let size = entries.first().ok_or(Error::Variable("a list with no entries"))?.data.len();
    if entries.iter().any(|entry| entry.data.len() != size) {
        return Err(Error::Variable("a list's entries differ in size"));
    }
    let too_large = || Error::Variable("a list larger than its size field holds");
    let entry_size = u32::try_from(OWNER + size).map_err(|_| too_large())?;
    let list_size = entries
        .len()
        .checked_mul(OWNER + size)
        .and_then(|bytes| bytes.checked_add(LIST_HEADER))
        .and_then(|bytes| u32::try_from(bytes).ok())
        .ok_or_else(too_large)?;
    let mut out = Vec::with_capacity(list_size as usize);
    out.extend_from_slice(&kind.0);
    out.extend_from_slice(&list_size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&entry_size.to_le_bytes());
    for entry in entries {
        out.extend_from_slice(&entry.owner.0);
        out.extend_from_slice(entry.data);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
