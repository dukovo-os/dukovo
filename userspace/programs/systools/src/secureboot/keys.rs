// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The owner's own keys on disk (ADR 0967; design 1.2 step 1b, 5.3):
//! `secureboot keys create` makes the PK, KEK and db keys and keeps them
//! in [`own::STATE`](super::own::STATE), and `sign` and `enroll own` read
//! them back here. Each certificate is a PEM file; each private key is
//! PKCS #8 encrypted with age's scrypt recipient under one passphrase, so
//! a copy of the folder gives nothing away.
//!
//! Every file is written whole or not at all, and the keys are never
//! overwritten: a folder that holds any of them is refused. When a key
//! does not open, [`Unlock`] says whether the passphrase was wrong or the
//! file is damaged.

use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use age::{Decryptor, Encryptor};
use authenticode::Signer;
use authenticode::auth2::Time;
use authenticode::cert::make::{MAX_COMMON_NAME, Use};
use authenticode::key::KeyFile;

use super::keygen;
use super::passphrase::Passphrase;
use crate::cert::inspect;

/// Which of the owner's three keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The platform key, the owner of the machine.
    Pk,
    /// The key that signs changes of db and dbx.
    Kek,
    /// The key that signs boot programs.
    Db,
}

impl Role {
    /// The three, in the order they are made and written.
    pub const ALL: [Role; 3] = [Role::Pk, Role::Kek, Role::Db];

    /// What it is called in a name and a message.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Role::Pk => "PK",
            Role::Kek => "KEK",
            Role::Db => "db",
        }
    }

    /// The PEM file of its certificate.
    #[must_use]
    pub fn certificate_file(self) -> &'static str {
        match self {
            Role::Pk => "pk.pem",
            Role::Kek => "kek.pem",
            Role::Db => "db.pem",
        }
    }

    /// The file of its encrypted private key.
    #[must_use]
    pub fn key_file(self) -> &'static str {
        match self {
            Role::Pk => "pk.key.age",
            Role::Kek => "kek.key.age",
            Role::Db => "db.key.age",
        }
    }

    fn usage(self) -> Use {
        if self == Role::Db { Use::Programs } else { Use::Variables }
    }
}

/// Why a key did not open.
#[derive(Debug, PartialEq, Eq)]
pub enum Unlock {
    /// The passphrase is not the one the key was encrypted under.
    Wrong,
    /// The files cannot be read, or are not a key and its certificate.
    Failed(String),
}

impl std::fmt::Display for Unlock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unlock::Wrong => f.write_str("that is not the passphrase of your Secure Boot keys"),
            Unlock::Failed(why) => f.write_str(why),
        }
    }
}

/// The files of the owner's keys that `state` holds.
#[must_use]
pub fn held(state: &Path) -> Vec<&'static str> {
    Role::ALL
        .iter()
        .flat_map(|role| [role.certificate_file(), role.key_file()])
        .filter(|name| state.join(name).symlink_metadata().is_ok())
        .collect()
}

/// Fails when `state` holds any of the owner's key files: a key is never
/// overwritten.
///
/// # Errors
///
/// The reason, naming the folder and the files.
pub fn refuse_if_held(state: &Path) -> Result<(), String> {
    let present = held(state);
    if present.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} holds keys already ({}): a key is never overwritten. Nothing was changed.",
        state.display(),
        present.join(", ")
    ))
}

/// `YYYY-MM-DD` of `made`.
fn date(made: Time) -> String {
    format!("{:04}-{:02}-{:02}", made.year, made.month, made.day)
}

/// The common name of `role`'s certificate: `<host> Secure Boot PK
/// 2026-12-04`, with the host name cut so that the whole fits a common
/// name.
#[must_use]
pub fn common_name(host: &str, role: Role, made: Time) -> String {
    let tail = format!("Secure Boot {} {}", role.label(), date(made));
    let room = MAX_COMMON_NAME.saturating_sub(tail.chars().count() + 1);
    let host: String = host.trim().chars().take(room).collect();
    if host.is_empty() { tail } else { format!("{host} {tail}") }
}

/// The base-2 logarithm of scrypt's cost for a key file: 2^18 blocks of
/// 1 KiB, 256 MiB of memory and about half a second on a current CPU.
/// age's own choice is timed on the machine and aims at a second, which
/// on a fast CPU asks 1 GiB or more of memory and stops the system on a
/// small machine; a fixed cost also opens on any machine that made it.
pub const WORK_FACTOR: u8 = 18;

/// Encrypts `bytes` under `passphrase` with age's scrypt recipient.
/// `work_factor` is the base-2 logarithm of its cost, which tests lower;
/// `None` takes [`WORK_FACTOR`].
fn seal(bytes: &[u8], passphrase: &Passphrase, work_factor: Option<u8>) -> Result<Vec<u8>, String> {
    let mut recipient = age::scrypt::Recipient::new(passphrase.secret());
    recipient.set_work_factor(work_factor.unwrap_or(WORK_FACTOR));
    let encryptor = Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
        .map_err(|err| format!("encrypting a key: {err}"))?;
    let mut sealed = Vec::new();
    let mut writer =
        encryptor.wrap_output(&mut sealed).map_err(|err| format!("encrypting a key: {err}"))?;
    writer.write_all(bytes).map_err(|err| format!("encrypting a key: {err}"))?;
    writer.finish().map_err(|err| format!("encrypting a key: {err}"))?;
    Ok(sealed)
}

/// Decrypts what [`seal`] made.
fn open(sealed: &[u8], passphrase: &Passphrase) -> Result<Vec<u8>, Unlock> {
    let failed = |err: age::DecryptError| Unlock::Failed(format!("the key file: {err}"));
    let decryptor = Decryptor::new_buffered(sealed).map_err(failed)?;
    let mut identity = age::scrypt::Identity::new(passphrase.secret());
    // age's limit is timed on this machine; a slow one would refuse a file
    // that [`seal`] made at the fixed cost.
    identity.set_max_work_factor(WORK_FACTOR);
    let mut reader = match decryptor.decrypt(std::iter::once(&identity as &dyn age::Identity)) {
        Ok(reader) => reader,
        Err(
            age::DecryptError::DecryptionFailed
            | age::DecryptError::NoMatchingKeys
            | age::DecryptError::KeyDecryptionFailed
            | age::DecryptError::InvalidMac,
        ) => return Err(Unlock::Wrong),
        Err(err) => return Err(failed(err)),
    };
    let mut plain = Vec::new();
    if let Err(err) = reader.read_to_end(&mut plain) {
        accounts::wipe(&mut plain);
        return Err(Unlock::Failed(format!("the key file: {err}")));
    }
    Ok(plain)
}

/// Writes `bytes` as the file `path` with `mode` from its first byte,
/// beside it first and renamed over it, so that it is whole or not there,
/// and syncs its folder so that the new name lasts: a power cut after the
/// keys are enrolled must not lose the key that signs for them.
fn write_whole(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let _ = std::fs::remove_file(&partial);
    let mut file =
        std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&partial)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(&partial, path)?;
    match path.parent().map(|folder| std::fs::File::open(folder).and_then(|f| f.sync_all())) {
        // A filesystem with no folders to sync has the name already.
        Some(Err(err))
            if !matches!(
                err.kind(),
                std::io::ErrorKind::Unsupported | std::io::ErrorKind::InvalidInput
            ) =>
        {
            Err(err)
        }
        _ => Ok(()),
    }
}

/// Makes the three keys and writes their files in `state`, which is made
/// root's alone when it is not there. Returns the files, in the order
/// they were written.
///
/// # Errors
///
/// The reason, when `state` holds any of the files already (a key is never
/// overwritten), no random numbers come, or a file cannot be written; the
/// files this call wrote are taken away again.
pub fn create(
    state: &Path,
    host: &str,
    made: Time,
    passphrase: &Passphrase,
    work_factor: Option<u8>,
) -> Result<Vec<PathBuf>, String> {
    refuse_if_held(state)?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(state)
        .map_err(|err| format!("{}: {err}", state.display()))?;
    let mut written = Vec::new();
    let result = write_all(state, host, made, passphrase, work_factor, &mut written);
    if result.is_err() {
        for path in &written {
            // The file may be what failed to appear, and the error that
            // matters is the one being returned.
            let _ = std::fs::remove_file(path);
        }
    }
    result.map(|()| written)
}

fn write_all(
    state: &Path,
    host: &str,
    made: Time,
    passphrase: &Passphrase,
    work_factor: Option<u8>,
    written: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let mut put = |name: &str, bytes: &[u8], mode: u32| {
        let path = state.join(name);
        write_whole(&path, bytes, mode).map_err(|err| format!("{}: {err}", path.display()))?;
        written.push(path);
        Ok::<(), String>(())
    };
    for role in Role::ALL {
        let pkcs8 = keygen::new_key()?;
        let name = common_name(host, role, made);
        let key = keygen::self_signed(&pkcs8, &name, role.usage(), made)?;
        let sealed = seal(pkcs8.as_bytes(), passphrase, work_factor)?;
        put(role.key_file(), &sealed, 0o600)?;
        let pem = inspect::pem_encode("CERTIFICATE", key.certificate());
        put(role.certificate_file(), pem.as_bytes(), 0o644)?;
    }
    Ok(())
}

/// The DER of `role`'s certificate in `state`.
///
/// # Errors
///
/// The reason, when the file is missing or is not one PEM certificate.
pub fn certificate(state: &Path, role: Role) -> Result<Vec<u8>, String> {
    let path = state.join(role.certificate_file());
    let text = std::fs::read_to_string(&path).map_err(|err| {
        format!("{}: {err}; `secureboot keys create` makes your keys", path.display())
    })?;
    let blocks = inspect::pem_blocks(&text).map_err(|why| format!("{}: {why}", path.display()))?;
    match <[inspect::Block; 1]>::try_from(blocks) {
        Ok([block]) if block.label == "CERTIFICATE" => Ok(block.der),
        _ => Err(format!("{} does not hold exactly one certificate", path.display())),
    }
}

/// `role`'s key in `state`, decrypted with `passphrase`.
///
/// # Errors
///
/// [`Unlock::Wrong`] for another passphrase, [`Unlock::Failed`] for files
/// that are missing or damaged.
pub fn unlock(state: &Path, role: Role, passphrase: &Passphrase) -> Result<KeyFile, Unlock> {
    let certificate = certificate(state, role).map_err(Unlock::Failed)?;
    let path = state.join(role.key_file());
    let sealed =
        std::fs::read(&path).map_err(|err| Unlock::Failed(format!("{}: {err}", path.display())))?;
    let mut pkcs8 = open(&sealed, passphrase)?;
    let key = KeyFile::new(&pkcs8, certificate)
        .map_err(|err| Unlock::Failed(format!("{}: {err}", path.display())));
    accounts::wipe(&mut pkcs8);
    key
}

#[cfg(test)]
mod tests;
