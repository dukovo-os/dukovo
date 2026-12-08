// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `secure-boot update`: a write of db or dbx that the Secure Boot CA
//! signed (ADR 0965). The CA is also Dukovo's KEK entry on machines that
//! enrolled it, so firmware takes a write signed by its key in slot 93:
//! adding a certificate to dbx revokes a signing key that was lost, and to
//! db trusts one. `secureboot update-dbx` applies the file on a machine.

use authenticode::Signer;
use authenticode::auth2::{self, APPEND_WRITE, IMAGE_SECURITY_DATABASE, KEY_VARIABLE, Time};
use authenticode::cert::Certificate;
use authenticode::esl::{self, CERT_X509, Entry};

use super::OWNER;

/// The data to write to `variable` (`db` or `dbx`) to append the
/// certificate `certificate` (DER), signed by `signer` and stamped `seconds`
/// since 1970. An append is accepted whatever the variable's last time.
///
/// # Errors
///
/// If `variable` is neither, `certificate` is not a certificate, or the
/// signer fails.
pub fn payload(
    variable: &str,
    certificate: &[u8],
    seconds: i64,
    signer: &dyn Signer,
) -> Result<Vec<u8>, String> {
    if !matches!(variable, "db" | "dbx") {
        return Err(format!("--var takes db or dbx, not {variable}"));
    }
    Certificate::parse(certificate).map_err(|err| format!("the certificate: {err}"))?;
    let list = esl::write(CERT_X509, &[Entry { owner: OWNER, data: certificate }])
        .map_err(|err| err.to_string())?;
    let write = auth2::Write {
        name: variable,
        vendor: IMAGE_SECURITY_DATABASE,
        attributes: KEY_VARIABLE | APPEND_WRITE,
        time: Time::from_unix(seconds).ok_or_else(|| {
            format!("{seconds} seconds is not a time a variable's write can have")
        })?,
        data: &list,
    };
    auth2::signed(&write, signer).map_err(|err| err.to_string())
}
