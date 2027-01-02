// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What authd keeps of each person's security keys and cards: one file of
//! JSON for an account, named by its number. It holds no secret, but it
//! decides who signs in, so only root reads or writes it. A file that does
//! not read whole counts for nothing: the password signs in meanwhile.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use accounts::security_keys::{KEYS_MAX, KeyKind, KeyShown, KeyUse, label_ok};
use serde::{Deserialize, Serialize};

use super::super::replace;
use crate::util;

/// The folder of the files.
pub(in super::super) const FOLDER: &str = "/system/state/authd/security-keys";

/// The format of a file.
const FORMAT: u32 = 1;

/// The bytes of a handle, by which a security key knows the account.
pub(super) const HANDLE: usize = 32;

/// An account's file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub(super) struct Kept {
    format: u32,
    /// The account as security keys are told it: random, as the key may tell
    /// it to others.
    #[serde(with = "base64url")]
    pub(super) handle: Vec<u8>,
    /// The number of the next key. None is given twice, so that a number
    /// that a person read earlier names no other key later.
    next: u32,
    /// Whether the person was told that a sign-in with a key leaves their
    /// keyring locked.
    #[serde(default)]
    pub(super) told_of_keyring: bool,
    pub(super) keys: Vec<Key>,
}

/// A key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub(super) struct Key {
    pub(super) number: u32,
    #[serde(with = "kind")]
    pub(super) kind: KeyKind,
    pub(super) label: String,
    #[serde(with = "uses")]
    pub(super) uses: Vec<KeyUse>,
    /// A security key's COSE_Key, and a card key's SubjectPublicKeyInfo.
    #[serde(with = "base64url")]
    pub(super) public: Vec<u8>,
    /// The credential's ID; none of a card.
    #[serde(with = "base64url", default)]
    pub(super) credential: Vec<u8>,
    /// How often the security key said it signed, when it signed last.
    #[serde(default)]
    pub(super) count: u32,
    /// Seconds since 1970.
    pub(super) added: i64,
    pub(super) used: Option<i64>,
}

impl Kept {
    /// The file of an account that has none yet, with its new `handle`.
    pub(super) fn new(handle: [u8; HANDLE]) -> Kept {
        Kept {
            format: FORMAT,
            handle: handle.to_vec(),
            next: 1,
            told_of_keyring: false,
            keys: Vec::new(),
        }
    }

    fn path(folder: &Path, account: u32) -> PathBuf {
        folder.join(account.to_string())
    }

    /// The file of the account numbered `account`, or `None` if it has none.
    pub(super) fn read(folder: &Path, account: u32) -> Result<Option<Kept>, String> {
        let path = Kept::path(folder, account);
        match fs::read_to_string(&path) {
            Ok(text) => {
                Kept::parse(&text).map(Some).map_err(|why| format!("{}: {why}", path.display()))
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => {
                Err(format!("cannot read {}: {}", path.display(), util::strip_os_error(&err)))
            }
        }
    }

    fn parse(text: &str) -> Result<Kept, String> {
        let kept: Kept = serde_json::from_str(text).map_err(|err| err.to_string())?;
        if kept.format != FORMAT {
            return Err(format!("its format {} is not one of this system", kept.format));
        }
        let twice = |at: usize, key: &Key| kept.keys[..at].iter().any(|k| k.number == key.number);
        let wrong = kept.keys.iter().enumerate().any(|(at, key)| {
            twice(at, key)
                || key.number >= kept.next
                || !label_ok(&key.label)
                || (key.kind == KeyKind::SecurityKey && key.credential.is_empty())
        });
        if wrong || kept.keys.len() > KEYS_MAX {
            return Err("its keys are not as authd writes them".into());
        }
        Ok(kept)
    }

    /// Writes the file, whole or not at all.
    pub(super) fn write(&self, folder: &Path, account: u32) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|err| err.to_string())?;
        replace(&Kept::path(folder, account).to_string_lossy(), &(text + "\n"), 0o600)
    }

    /// Removes the file, as the account goes.
    pub(super) fn remove(folder: &Path, account: u32) -> Result<(), String> {
        let path = Kept::path(folder, account);
        match fs::remove_file(&path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => {
                Err(format!("cannot remove {}: {}", path.display(), util::strip_os_error(&err)))
            }
            _ => Ok(()),
        }
    }

    /// Adds `key` under the next number, which it returns.
    pub(super) fn add(&mut self, mut key: Key) -> u32 {
        let number = self.next;
        self.next = number.saturating_add(1);
        key.number = number;
        self.keys.push(key);
        number
    }

    /// The keys of `kind` that stand in for the password at `what`.
    pub(super) fn of(&self, kind: KeyKind, what: KeyUse) -> impl Iterator<Item = &Key> {
        self.keys.iter().filter(move |key| key.kind == kind && key.uses.contains(&what))
    }

    /// The IDs of the security keys' credentials for `what`.
    pub(super) fn credentials(&self, what: KeyUse) -> Vec<Vec<u8>> {
        self.of(KeyKind::SecurityKey, what).map(|key| key.credential.clone()).collect()
    }

    pub(super) fn shown(&self) -> Vec<KeyShown> {
        self.keys.iter().map(Key::shown).collect()
    }
}

impl Key {
    pub(super) fn shown(&self) -> KeyShown {
        KeyShown {
            number: self.number,
            kind: self.kind,
            uses: self.uses.clone(),
            added: self.added,
            used: self.used,
            label: self.label.clone(),
        }
    }
}

/// Bytes as base64url without padding.
mod base64url {
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use serde::{Deserialize as _, Deserializer, Serializer, de};

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&URL_SAFE_NO_PAD.encode(bytes))
    }

    pub(super) fn deserialize<'a, D: Deserializer<'a>>(from: D) -> Result<Vec<u8>, D::Error> {
        URL_SAFE_NO_PAD.decode(String::deserialize(from)?).map_err(de::Error::custom)
    }
}

/// A kind of key as its word.
mod kind {
    use accounts::security_keys::KeyKind;
    use serde::{Deserialize as _, Deserializer, Serializer, de};

    // serde hands every field over by reference.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub(super) fn serialize<S: Serializer>(kind: &KeyKind, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(kind.word())
    }

    pub(super) fn deserialize<'a, D: Deserializer<'a>>(from: D) -> Result<KeyKind, D::Error> {
        let word = String::deserialize(from)?;
        KeyKind::of(&word).ok_or_else(|| de::Error::custom("no kind of key"))
    }
}

/// Uses as their words, a comma between.
mod uses {
    use accounts::security_keys::KeyUse;
    use serde::{Deserialize as _, Deserializer, Serializer, de};

    pub(super) fn serialize<S: Serializer>(uses: &[KeyUse], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&KeyUse::words(uses))
    }

    pub(super) fn deserialize<'a, D: Deserializer<'a>>(from: D) -> Result<Vec<KeyUse>, D::Error> {
        let words = String::deserialize(from)?;
        KeyUse::list(&words).ok_or_else(|| de::Error::custom("no uses of a key"))
    }
}
