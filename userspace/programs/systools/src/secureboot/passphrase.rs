// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The passphrase that protects the owner's own Secure Boot keys (ADR
//! 0967): asked at the terminal with the echo off, or read from a file
//! for tests and automation that have no terminal. [`keys`](super::keys)
//! encrypts the private keys under it and decrypts them with it, and
//! `sign` and `enroll own` ask for it.
//!
//! A passphrase kept in memory is overwritten with zeros when it is
//! dropped, as `prompt` and `accounts` do with a password. A file that
//! holds one is refused unless only root can read it, since a file others
//! can read protects nothing.

use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use age::secrecy::SecretString;

use crate::prompt::{self, Answer};

/// The most a passphrase file is read for: its first line is the
/// passphrase, and no person's is longer than this.
const LONGEST: u64 = 4096;

/// A passphrase, never empty, wiped when dropped.
pub struct Passphrase(Vec<u8>);

impl std::fmt::Debug for Passphrase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Passphrase(..)")
    }
}

impl Drop for Passphrase {
    fn drop(&mut self) {
        accounts::wipe(&mut self.0);
    }
}

impl Passphrase {
    /// `bytes` as a passphrase, which they own from now on.
    ///
    /// # Errors
    ///
    /// If `bytes` is empty, which protects nothing, or is not text, which
    /// age takes only as UTF-8.
    pub fn new(mut bytes: Vec<u8>) -> Result<Passphrase, String> {
        if bytes.is_empty() {
            return Err(String::from("an empty passphrase protects nothing"));
        }
        if std::str::from_utf8(&bytes).is_err() {
            accounts::wipe(&mut bytes);
            return Err(String::from("a passphrase is text: this one is not valid UTF-8"));
        }
        Ok(Passphrase(bytes))
    }

    /// `first` as a passphrase when `second`, typed again, is the same.
    ///
    /// # Errors
    ///
    /// If they differ, or [`Passphrase::new`] refuses it.
    pub fn of_pair(first: Vec<u8>, mut second: Vec<u8>) -> Result<Passphrase, String> {
        let same = first == second;
        accounts::wipe(&mut second);
        let passphrase = Passphrase::new(first)?;
        if same { Ok(passphrase) } else { Err(String::from("the two passphrases differ")) }
    }

    /// The passphrase, for encrypt(8), which derives keys from it itself.
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// What age encrypts under.
    pub(super) fn secret(&self) -> SecretString {
        // `new` checked that it is UTF-8, so nothing is replaced.
        SecretString::from(String::from_utf8_lossy(&self.0).into_owned())
    }

    /// Asks for a passphrase at the terminal, twice when `twice`: for keys
    /// about to be made, which a mistyped passphrase would lock.
    ///
    /// # Errors
    ///
    /// If no passphrase was given, the two differ or it is refused by
    /// [`Passphrase::new`].
    pub fn ask(twice: bool) -> Result<Passphrase, String> {
        let first = line("Passphrase for your Secure Boot keys: ")?;
        if !twice {
            return Passphrase::new(first);
        }
        let again = line("Passphrase again: ")?;
        Passphrase::of_pair(first, again)
    }

    /// The first line of the file `path`, as the passphrase, when `owner`
    /// owns the file (root, for the command) and neither its group nor
    /// others may read or write it.
    ///
    /// # Errors
    ///
    /// The reason, when the file is refused or cannot be read, or its
    /// first line is empty.
    pub fn from_file(path: &Path, owner: u32) -> Result<Passphrase, String> {
        let shown = path.display();
        let file = std::fs::File::open(path).map_err(|err| format!("{shown}: {err}"))?;
        let meta = file.metadata().map_err(|err| format!("{shown}: {err}"))?;
        if !meta.is_file() {
            return Err(format!("{shown} is not a file"));
        }
        if let Some(why) = file_refusal(meta.uid(), meta.mode(), owner) {
            return Err(format!("{shown}: {why}"));
        }
        let mut bytes = Vec::new();
        file.take(LONGEST).read_to_end(&mut bytes).map_err(|err| format!("{shown}: {err}"))?;
        let first = bytes.split(|&byte| byte == b'\n').next().unwrap_or_default().to_vec();
        accounts::wipe(&mut bytes);
        Passphrase::new(first).map_err(|why| format!("{shown}: its first line: {why}"))
    }
}

/// Why a passphrase file owned by `uid` with `mode` is not read, if it is
/// not: only `owner` may own it, and only its owner may read or write it.
#[must_use]
pub fn file_refusal(uid: u32, mode: u32, owner: u32) -> Option<String> {
    if uid != owner {
        let who = if owner == 0 { String::from("root") } else { format!("user {owner}") };
        return Some(format!(
            "a passphrase file must be owned by {who}, and this one is owned by user {uid}"
        ));
    }
    if mode & 0o077 != 0 {
        return Some(format!(
            "a passphrase file may not be readable or writable by its group or others (mode 0600 \
             or 0400), and this one has mode {:04o}",
            mode & 0o7777
        ));
    }
    None
}

/// One line asked with the echo off.
fn line(question: &str) -> Result<Vec<u8>, String> {
    match prompt::ask(question, false) {
        Ok(Answer::Line(line)) => Ok(line),
        Ok(Answer::Stopped) => Err(String::from("no passphrase was given")),
        Err(err) => Err(format!("reading the passphrase: {err}")),
    }
}

#[cfg(test)]
mod tests;
