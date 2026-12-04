// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A signed write of a key variable, as a file (`EFI_VARIABLE_AUTHENTICATION_2`
//! followed by signature lists, UEFI 2.10 section 8.2.2), and the names
//! of what signature lists hold. Microsoft's updates and Dukovo's own are
//! such files; `secureboot` reads them to say what they add and checks
//! the lists against the machine before it writes them as they are.

use authenticode::cert::Certificate;
use authenticode::esl::CERT_X509;

use super::vars::{self, Signature};

/// The `EFI_TIME` and the length of the `WIN_CERTIFICATE_UEFI_GUID` that
/// follows it, before the certificate's own header.
const TIME: usize = 16;

/// A `WIN_CERTIFICATE_UEFI_GUID`'s fixed fields: its header and the GUID of
/// the certificate's type.
const CERTIFICATE_HEADER: usize = 24;

/// `WIN_CERT_TYPE_EFI_GUID`, at bytes 6 and 7 of the certificate.
const TYPE_EFI_GUID: u16 = 0x0ef1;

/// A signed write read from a file: its bytes as the firmware takes them,
/// and the entries of the lists it carries.
#[derive(Debug)]
pub struct Payload {
    /// The file's name, for messages.
    pub name: String,
    /// The day it was made: the manifest's for Microsoft's files, which
    /// carry the same fixed time, or the write's own time.
    pub date: String,
    /// What the firmware adds or replaces: every entry of every list.
    pub entries: Vec<Signature>,
    bytes: Vec<u8>,
    lists_at: usize,
}

impl Payload {
    /// Reads the signed write `bytes` of the file `name`. `date` is the day
    /// the file is from, if its own time is not what to say.
    ///
    /// # Errors
    ///
    /// The reason, in words, when `bytes` is not a signed write holding
    /// signature lists.
    pub fn parse(name: &str, bytes: Vec<u8>, date: Option<String>) -> Result<Payload, String> {
        let not = |why: &str| format!("{name} is not a signed write of a key variable: {why}");
        let length = bytes
            .get(TIME..TIME + 4)
            .and_then(|field| <[u8; 4]>::try_from(field).ok())
            .map(u32::from_le_bytes)
            .ok_or_else(|| not("it is shorter than a signature's header"))?;
        let length = usize::try_from(length).map_err(|_| not("its signature is too long"))?;
        let kind =
            bytes.get(TIME + 6..TIME + 8).map(|field| u16::from_le_bytes([field[0], field[1]]));
        if length < CERTIFICATE_HEADER || kind != Some(TYPE_EFI_GUID) {
            return Err(not("its signature is not an EFI_GUID certificate"));
        }
        let lists_at = TIME
            .checked_add(length)
            .filter(|&at| at <= bytes.len())
            .ok_or_else(|| not("its signature runs past the file's end"))?;
        let entries = vars::entries(&bytes[lists_at..])
            .map_err(|why| format!("{name}: its signature lists do not read: {why}"))?;
        if entries.is_empty() {
            return Err(not("it holds no signature lists"));
        }
        let date = date.unwrap_or_else(|| time_text(&bytes));
        Ok(Payload { name: name.to_string(), date, entries, bytes, lists_at })
    }

    /// The write as the firmware takes it.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The signature lists the write carries.
    #[must_use]
    pub fn lists(&self) -> &[u8] {
        &self.bytes[self.lists_at..]
    }
}

/// The date of the write's own `EFI_TIME`: `2026-08-12`.
fn time_text(bytes: &[u8]) -> String {
    let year = u16::from_le_bytes([bytes[0], bytes[1]]);
    format!("{year:04}-{:02}-{:02}", bytes[2], bytes[3])
}

/// Whether two entries are the same signature: the same kind of entry with
/// the same data. The owner is left out, as the firmware leaves it out
/// when it drops an entry it holds already.
#[must_use]
pub fn same(a: &Signature, b: &Signature) -> bool {
    a.kind == b.kind && a.data == b.data
}

/// A certificate's common name, for messages.
#[must_use]
pub fn certificate_name(der: &[u8]) -> String {
    Certificate::parse(der)
        .ok()
        .and_then(|certificate| certificate.common_name())
        .unwrap_or_else(|| String::from("a certificate with no readable name"))
}

/// The common names of the X.509 certificates among `entries`.
#[must_use]
pub fn certificate_names<'a>(entries: impl IntoIterator<Item = &'a Signature>) -> Vec<String> {
    entries
        .into_iter()
        .filter(|entry| entry.kind == CERT_X509)
        .map(|entry| certificate_name(&entry.data))
        .collect()
}

#[cfg(test)]
mod tests;
