// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the encrypted root keeps of its own encryption, in [`FOLDER`],
//! which root alone reads and no backup holds (ADR 0979):
//!
//! - `machine.key`, 32 random bytes that open a keyslot of their own, so
//!   that an update seals the slot it wrote without asking for the
//!   passphrase. Whoever reads it is root on the running system, and could
//!   read the volume's key in the kernel's memory as well.
//! - `tpm`, there while the TPM is to open the disk, with the proof of its
//!   PIN if it has one, for the same reason.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use luks::Store;
use serde_json::{Value, json};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::members::Member;
use crate::tokens::Token;
use crate::{Error, random};

/// Where the files are, on the encrypted root.
pub const FOLDER: &str = "system/state/encryption";

/// The bytes of the machine's key.
pub const KEY: usize = 32;

/// PBKDF2's iterations for a PIN's proof. The TPM stops taking PINs after a
/// few wrong ones; these are for who reads the proof from the root and
/// wonders what else its person uses the PIN for.
const PIN_ITERATIONS: u32 = 100_000;

/// The machine's own key.
pub type Key = Zeroizing<[u8; KEY]>;

/// How the TPM is asked.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Tpm {
    /// The PIN's salt and its proof, which is what the TPM is given.
    pub pin: Option<([u8; 16], Zeroizing<[u8; 32]>)>,
}

impl Tpm {
    /// With `pin`, or with none if it is empty.
    ///
    /// # Errors
    ///
    /// If the kernel gives no random bytes.
    pub fn with_pin(pin: &str) -> Result<Tpm, Error> {
        if pin.is_empty() {
            return Ok(Tpm::default());
        }
        let salt = *random::<16>()?;
        Ok(Tpm { pin: Some((salt, pin_proof(pin, &salt))) })
    }

    /// What the TPM is given for the PIN; empty for none.
    #[must_use]
    pub fn proof(&self) -> &[u8] {
        self.pin.as_ref().map_or(&[], |(_, proof)| &proof[..])
    }
}

/// What the TPM is given in place of `pin`.
#[must_use]
pub fn pin_proof(pin: &str, salt: &[u8; 16]) -> Zeroizing<[u8; 32]> {
    let mut proof = Zeroizing::new([0; 32]);
    pbkdf2::pbkdf2_hmac::<Sha256>(pin.as_bytes(), salt, PIN_ITERATIONS, &mut *proof);
    proof
}

/// Makes a key for `members` if one of them has none, in place of what the
/// others have, and gives it, for [`Files::keep_key`]. `None` if all have
/// one, or if one of them was not opened, which is then not left without
/// what the others get.
///
/// # Errors
///
/// If there are no random bytes, or a header has no room or cannot be
/// written.
pub fn make_key<S: Store>(members: &mut [Member<S>]) -> Result<Option<Key>, Error> {
    let is_key = |token: &Token| matches!(token, Token::Machine(_));
    let has = |member: &Member<S>| member.tokens().iter().any(|(_, token)| is_key(token));
    if members.iter().all(has) || !members.iter().all(Member::is_open) {
        return Ok(None);
    }
    let key = random::<KEY>()?;
    for member in members {
        member.remove(is_key)?;
        member.add(&key[..], Token::Machine)?;
    }
    Ok(Some(key))
}

/// The files of the root at a folder: `/`, or where an installer has it.
#[derive(Clone, Debug)]
pub struct Files(PathBuf);

impl Files {
    /// Of the root at `root`.
    #[must_use]
    pub fn of(root: &Path) -> Files {
        Files(root.join(FOLDER))
    }

    /// Of a root whose `/system/state` is the folder `state`, as an
    /// installer has the subvolume mounted.
    #[must_use]
    pub fn in_state(state: &Path) -> Files {
        Files(state.join("encryption"))
    }

    /// The machine's key, if there is one.
    ///
    /// # Errors
    ///
    /// If it cannot be read, or is not a key.
    pub fn key(&self) -> Result<Option<Key>, Error> {
        let Some(mut file) = there(File::open(self.0.join("machine.key")))? else {
            return Ok(None);
        };
        let mut key = Key::default();
        file.read_exact(&mut *key)?;
        Ok(Some(key))
    }

    /// Keeps `key`.
    ///
    /// # Errors
    ///
    /// If it cannot be written.
    pub fn keep_key(&self, key: &Key) -> Result<(), Error> {
        self.keep("machine.key", &key[..])
    }

    /// How the TPM is asked, or `None` if it is not to open the disk.
    ///
    /// # Errors
    ///
    /// If the file cannot be read, or is not as it was written: nothing is
    /// sealed then, rather than without the PIN a person chose.
    pub fn tpm(&self) -> Result<Option<Tpm>, Error> {
        let Some(text) = there(fs::read(self.0.join("tpm")))? else { return Ok(None) };
        let text = Zeroizing::new(text);
        let damaged = || io::Error::new(io::ErrorKind::InvalidData, "the file is damaged");
        let value: Value = serde_json::from_slice(&text).map_err(|_| damaged())?;
        if value == json!({}) {
            return Ok(Some(Tpm::default()));
        }
        let bytes = |field: &str| {
            let bytes = value.get(field).and_then(Value::as_str).unwrap_or_default();
            BASE64.decode(bytes).map(Zeroizing::new).map_err(|_| damaged())
        };
        let (salt, proof) = (bytes("pin_salt")?, bytes("pin_proof")?);
        let salt = salt.as_slice().try_into().map_err(|_| damaged())?;
        let proof: [u8; 32] = proof.as_slice().try_into().map_err(|_| damaged())?;
        let pin = Some((salt, Zeroizing::new(proof)));
        Ok(Some(Tpm { pin }))
    }

    /// Keeps how the TPM is asked, or with `None` that it is not.
    ///
    /// # Errors
    ///
    /// If it cannot be written or removed.
    pub fn keep_tpm(&self, tpm: Option<&Tpm>) -> Result<(), Error> {
        let Some(tpm) = tpm else {
            there(fs::remove_file(self.0.join("tpm")))?;
            return Ok(());
        };
        let value = match &tpm.pin {
            Some((salt, proof)) => json!({
                "pin_salt": BASE64.encode(salt),
                "pin_proof": BASE64.encode(&proof[..]),
            }),
            None => json!({}),
        };
        self.keep("tpm", Zeroizing::new(value.to_string()).as_bytes())
    }

    /// Writes the file `name`, whole or not at all, for root alone.
    fn keep(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.0)?;
        let (path, new) = (self.0.join(name), self.0.join(format!("{name}.new")));
        there(fs::remove_file(&new))?;
        let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&new, &path)?;
        Ok(File::open(&self.0)?.sync_all()?)
    }
}

/// `result`, or `None` where there is no such file.
fn there<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn what_is_kept_reads_back_and_is_roots_alone() {
        let root = std::env::temp_dir().join(format!("root-encryption-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let files = Files::of(&root);
        assert!(files.key().unwrap().is_none() && files.tpm().unwrap().is_none());
        files.keep_tpm(None).unwrap();

        let key = random::<KEY>().unwrap();
        files.keep_key(&key).unwrap();
        files.keep_key(&key).unwrap();
        assert_eq!(files.key().unwrap(), Some(key));
        for tpm in [Tpm::default(), Tpm::with_pin("2468").unwrap()] {
            files.keep_tpm(Some(&tpm)).unwrap();
            assert!(files.tpm().unwrap() == Some(tpm));
        }
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&root.join(FOLDER)), 0o700);
        assert_eq!(mode(&root.join(FOLDER).join("machine.key")), 0o600);
        files.keep_tpm(None).unwrap();
        assert!(files.tpm().unwrap().is_none());
        for name in ["machine.key", "tpm"] {
            fs::write(root.join(FOLDER).join(name), b"short").unwrap();
        }
        assert!(files.key().is_err() && files.tpm().is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
