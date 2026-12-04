// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Signed writes of the firmware's key variables (UEFI 2.10, section
//! 8.2.2): the data of a `SetVariable` call on PK, KEK, db or dbx is an
//! `EFI_VARIABLE_AUTHENTICATION_2` (a time and a certificate) and then the
//! new contents, signature lists ([`crate::esl`]).
//!
//! The certificate is PKCS #7 signed data, as the specification has it:
//! SHA-256, the content `id-data` and left out (detached), no signed
//! attributes, so that the signature is over the message itself: the
//! variable's name in UCS-2 without its NUL, its vendor GUID, its
//! attributes, the time and the new contents. In user mode the firmware
//! takes a write of PK signed by PK's key, of KEK by PK's, and of db and
//! dbx by a KEK's ([`signed`]). In setup mode it takes them with no
//! signature ([`unsigned`]), which is how `secureboot enroll` writes db,
//! KEK and dbx before it writes PK.

use crate::cert::Certificate;
use crate::der;
use crate::esl::Guid;
use crate::pkcs7::{sign_checked, signed_data, signer_info};
use crate::{Error, Signer, oid};

/// `EFI_VARIABLE_NON_VOLATILE`.
pub const NON_VOLATILE: u32 = 0x01;
/// `EFI_VARIABLE_BOOTSERVICE_ACCESS`.
pub const BOOTSERVICE_ACCESS: u32 = 0x02;
/// `EFI_VARIABLE_RUNTIME_ACCESS`.
pub const RUNTIME_ACCESS: u32 = 0x04;
/// `EFI_VARIABLE_TIME_BASED_AUTHENTICATED_WRITE_ACCESS`.
pub const TIME_BASED_AUTHENTICATED_WRITE_ACCESS: u32 = 0x20;
/// `EFI_VARIABLE_APPEND_WRITE`: the lists are added to the variable's,
/// and an entry it holds already is not added twice.
pub const APPEND_WRITE: u32 = 0x40;
/// The attributes every Secure Boot key variable has.
pub const KEY_VARIABLE: u32 =
    NON_VOLATILE | BOOTSERVICE_ACCESS | RUNTIME_ACCESS | TIME_BASED_AUTHENTICATED_WRITE_ACCESS;

/// `EFI_GLOBAL_VARIABLE`: the vendor of PK and KEK.
pub const GLOBAL_VARIABLE: Guid = Guid::from_fields(
    0x8be4_df61,
    0x93ca,
    0x11d2,
    [0xaa, 0x0d, 0x00, 0xe0, 0x98, 0x03, 0x2b, 0x8c],
);
/// `EFI_IMAGE_SECURITY_DATABASE_GUID`: the vendor of db and dbx.
pub const IMAGE_SECURITY_DATABASE: Guid = Guid::from_fields(
    0xd719_b2cb,
    0x3d3a,
    0x4596,
    [0xa3, 0xbc, 0xda, 0xd0, 0x0e, 0x67, 0x65, 0x6f],
);
/// `EFI_CERT_TYPE_PKCS7_GUID`: the certificate is PKCS #7 signed data.
const CERT_TYPE_PKCS7: Guid = Guid::from_fields(
    0x4aaf_d29d,
    0x68df,
    0x49ee,
    [0x8a, 0xa9, 0x34, 0x7d, 0x37, 0x56, 0x65, 0xa7],
);
/// `WIN_CERT_REVISION_2_0`.
const REVISION: u16 = 0x0200;
/// `WIN_CERT_TYPE_EFI_GUID`: a certificate whose type a GUID names.
const TYPE_EFI_GUID: u16 = 0x0ef1;
/// The size of a `WIN_CERTIFICATE_UEFI_GUID` before its certificate: its
/// header and the type's GUID.
const CERTIFICATE_HEADER: u32 = 8 + 16;

/// An `EFI_TIME` in UTC, to the second. A time-based write must carry a
/// time later than the variable's last, except an append.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    /// 1900 to 9999.
    pub year: u16,
    /// 1 to 12.
    pub month: u8,
    /// 1 to 31.
    pub day: u8,
    /// 0 to 23.
    pub hour: u8,
    /// 0 to 59.
    pub minute: u8,
    /// 0 to 59.
    pub second: u8,
}

impl Time {
    /// The time `seconds` after 1970-01-01 00:00:00 UTC; `None` outside
    /// the years 1900 to 9999 that an `EFI_TIME` holds.
    #[must_use]
    pub fn from_unix(seconds: i64) -> Option<Time> {
        let (days, second_of_day) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
        // The day's date in the proleptic Gregorian calendar, counted in
        // 400-year eras that start on 1 March, so that the leap day is the
        // last day of its year.
        let from_era_start = days.checked_add(719_468)?;
        let era = from_era_start.div_euclid(146_097);
        let day_of_era = from_era_start.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_from_march = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
        let month = if month_from_march < 10 { month_from_march + 3 } else { month_from_march - 9 };
        let year = era * 400 + year_of_era + i64::from(month <= 2);
        Some(Time {
            year: u16::try_from(year).ok().filter(|year| (1900..=9999).contains(year))?,
            month: u8::try_from(month).ok()?,
            day: u8::try_from(day).ok()?,
            hour: u8::try_from(second_of_day / 3_600).ok()?,
            minute: u8::try_from(second_of_day / 60 % 60).ok()?,
            second: u8::try_from(second_of_day % 60).ok()?,
        })
    }

    /// The `EFI_TIME` of the time: nanoseconds, time zone and daylight
    /// saving zero, as the specification asks of these writes.
    fn bytes(self) -> [u8; 16] {
        let [y0, y1] = self.year.to_le_bytes();
        [
            y0,
            y1,
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ]
    }
}

/// A write of a key variable.
#[derive(Clone, Copy, Debug)]
pub struct Write<'a> {
    /// `PK`, `KEK`, `db` or `dbx`.
    pub name: &'a str,
    /// [`GLOBAL_VARIABLE`] for PK and KEK, [`IMAGE_SECURITY_DATABASE`] for
    /// db and dbx.
    pub vendor: Guid,
    /// [`KEY_VARIABLE`], with [`APPEND_WRITE`] to add to the variable.
    pub attributes: u32,
    /// When the write was made.
    pub time: Time,
    /// The new contents (or those to add): signature lists.
    pub data: &'a [u8],
}

impl Write<'_> {
    /// What the signer signs.
    fn message(&self) -> Vec<u8> {
        let mut message: Vec<u8> = self.name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        message.extend_from_slice(&self.vendor.0);
        message.extend_from_slice(&self.attributes.to_le_bytes());
        message.extend_from_slice(&self.time.bytes());
        message.extend_from_slice(self.data);
        message
    }

    /// The write's data for `SetVariable`: the time, a certificate of
    /// `length` bytes around `signed_data` (empty for none), and the
    /// contents.
    fn payload(&self, length: u32, signed_data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + length as usize + self.data.len());
        out.extend_from_slice(&self.time.bytes());
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&REVISION.to_le_bytes());
        out.extend_from_slice(&TYPE_EFI_GUID.to_le_bytes());
        out.extend_from_slice(&CERT_TYPE_PKCS7.0);
        out.extend_from_slice(signed_data);
        out.extend_from_slice(self.data);
        out
    }
}

/// The data of `write`, signed by `signer`, for `SetVariable` with
/// `write.attributes`.
///
/// # Errors
///
/// As [`crate::pkcs7::authenticode`] for the signer, and
/// [`Error::Variable`] for a certificate larger than its size field holds.
pub fn signed(write: &Write<'_>, signer: &dyn Signer) -> Result<Vec<u8>, Error> {
    let certificate = Certificate::parse(signer.certificate())?;
    let signature = sign_checked(signer, &certificate, &write.message())?;
    let signer_info = signer_info(&certificate, None, &signature);
    let encapsulated = der::sequence(&[&der::oid(oid::DATA)]);
    let signed_data = signed_data(&encapsulated, signer.certificate(), &[], &signer_info);
    let length = u32::try_from(signed_data.len())
        .ok()
        .and_then(|length| length.checked_add(CERTIFICATE_HEADER))
        .ok_or(Error::Variable("a write's certificate larger than its size field holds"))?;
    Ok(write.payload(length, &signed_data))
}

/// The data of `write` with no signature, which firmware in setup mode
/// takes for any key variable.
#[must_use]
pub fn unsigned(write: &Write<'_>) -> Vec<u8> {
    write.payload(CERTIFICATE_HEADER, &[])
}

#[cfg(test)]
mod tests;
