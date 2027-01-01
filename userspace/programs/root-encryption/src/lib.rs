// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The encrypted system disk (ADRs 0978 to 0982): what is between a LUKS2
//! header (`luks`), the TPM (`tpm2`) and the programs that install, start,
//! update and repair a system whose root is encrypted.
//!
//! - [`members`] finds the volumes the root is on, one or, on a mirror,
//!   one a disk, and opens all of them with one secret.
//! - [`tokens`] is what each volume's header says besides its keyslots:
//!   which root it holds, how to ask for the passphrase, and which keyslots
//!   no person types something for.
//! - [`fido`] is what a header says of a security key that opens it.
//! - [`recovery`] is the recovery key, 48 digits.
//! - [`machine`] is what the encrypted root keeps of its own encryption.
//! - [`predict`] says what the TPM's registers will hold when a slot
//!   starts, from the log of this start.
//! - [`seal`] keeps a secret of each slot sealed by the TPM to that.
//! - [`convert`] is the encryption of a plain root in place.
//!
//! A header is read before anything proves it genuine, so all that is in
//! one is taken for hostile: none of it does more than fail or ask.

#![forbid(unsafe_code)]

use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::DirBuilderExt as _;
use std::path::Path;
use std::{fmt, io};

use radix_abi::Status;

pub mod asking;
pub mod convert;
pub mod fido;
pub mod machine;
pub mod members;
pub mod predict;
pub mod recovery;
pub mod seal;
pub mod tokens;

/// Why something was not done.
#[derive(Debug)]
pub enum Error {
    /// A volume's header, or the disk under it.
    Luks(luks::Error),
    /// The TPM.
    Tpm(tpm2::Error),
    /// A file.
    Io(io::Error),
    /// A volume was not opened before, which what was asked needs.
    Locked(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Luks(err) => err.fmt(f),
            Error::Tpm(err) => err.fmt(f),
            Error::Io(err) => err.fmt(f),
            Error::Locked(name) => write!(f, "/devices/{name} is locked"),
        }
    }
}

impl std::error::Error for Error {}

impl From<luks::Error> for Error {
    fn from(err: luks::Error) -> Error {
        Error::Luks(err)
    }
}

impl From<tpm2::Error> for Error {
    fn from(err: tpm2::Error) -> Error {
        Error::Tpm(err)
    }
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Error {
        Error::Io(err)
    }
}

/// Sends the disk or partition `device` its request `request`
/// (radix-block(2)), which reads and writes `value`.
fn control(device: &File, request: u32, value: &mut [u8]) -> Result<(), Status> {
    // A block request has its bytes where its argument says, as on Linux.
    let address = value.as_mut_ptr() as u64;
    sysapi::kernel::control(device, request, address, value).map(drop)
}

/// Held while the headers of the system's disks are changed: each change
/// writes a header whole, as it was read before.
#[derive(Debug)]
pub struct Lock(#[expect(dead_code, reason = "closing it lets go")] File);

impl Lock {
    /// Waits until no other program changes them.
    ///
    /// # Errors
    ///
    /// If the lock's file cannot be made.
    pub fn take() -> io::Result<Lock> {
        let folder = Path::new("/system/live/encryption");
        fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
        let options = OpenOptions::new().write(true).create(true).truncate(false).to_owned();
        let file = options.open(folder.join("lock"))?;
        file.lock()?;
        Ok(Lock(file))
    }
}

/// `N` random bytes from the kernel.
fn random<const N: usize>() -> Result<zeroize::Zeroizing<[u8; N]>, Error> {
    let mut bytes = zeroize::Zeroizing::new([0; N]);
    getrandom::fill(&mut *bytes).map_err(|err| Error::Io(io::Error::other(err)))?;
    Ok(bytes)
}
