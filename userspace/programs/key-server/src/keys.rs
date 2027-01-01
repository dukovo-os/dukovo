// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keys of a server, a file each, in the form and under the names that
//! Tang gives its own: `THUMBPRINT.jwk` for one that is advertised, and
//! `.THUMBPRINT.jwk` for an older one that only answers for disks bound to
//! it. So the folder of a Tang server moves here by a copy, and back.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

use crate::exchange::new_key;
use crate::jose::{Jwk, Use};

/// The end of a key file's name.
const ENDING: &str = ".jwk";

/// The most keys of a folder: an advertisement of as many still fits in a
/// message.
const KEYS_MAX: usize = 100;

/// A key and its place.
#[derive(Clone)]
pub struct Held {
    /// The key, whole.
    pub key: Jwk,
    /// Whether new bindings may use it.
    pub is_advertised: bool,
    /// When its file was written.
    pub since: Option<SystemTime>,
    path: PathBuf,
}

/// The keys of a server.
pub struct Keys {
    folder: PathBuf,
    held: Vec<Held>,
    /// The files that hold no key a server can use, each with why.
    pub refused: Vec<String>,
}

impl Keys {
    /// Reads the keys in `folder`, which is made if it is not there.
    ///
    /// # Errors
    ///
    /// If the folder cannot be read. A file that holds no whole key is in
    /// [`Keys::refused`].
    pub fn open(folder: &Path) -> io::Result<Keys> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
        let mut keys = Keys { folder: folder.to_owned(), held: Vec::new(), refused: Vec::new() };
        let mut paths: Vec<PathBuf> = fs::read_dir(folder)?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<io::Result<_>>()?;
        paths.retain(|path| path.to_string_lossy().ends_with(ENDING));
        paths.sort();
        for path in paths {
            match read(&path) {
                Ok(_) if keys.held.len() == KEYS_MAX => {
                    keys.refused.push(format!("{}: more than {KEYS_MAX} keys", path.display()));
                }
                Ok(held) => keys.held.push(held),
                Err(why) => keys.refused.push(format!("{}: {why}", path.display())),
            }
        }
        Ok(keys)
    }

    /// Every key.
    pub fn all(&self) -> &[Held] {
        &self.held
    }

    /// The advertised keys for `purpose`.
    pub fn advertised(&self, purpose: Use) -> impl Iterator<Item = &Jwk> {
        self.held
            .iter()
            .filter(move |held| held.is_advertised && held.key.purpose == purpose)
            .map(|held| &held.key)
    }

    /// The key for `purpose` that goes by the thumbprint `name`, an older
    /// one too.
    pub fn named(&self, name: &str, purpose: Use) -> Option<&Jwk> {
        self.held
            .iter()
            .map(|held| &held.key)
            .find(|key| key.purpose == purpose && key.is_named(name))
    }

    /// Makes a pair of keys if the server has none to advertise; whether it
    /// did.
    ///
    /// # Errors
    ///
    /// If they cannot be written.
    pub fn make(&mut self) -> io::Result<bool> {
        let mut made = false;
        for purpose in [Use::Signing, Use::Exchange] {
            if self.advertised(purpose).next().is_none() {
                self.add(purpose)?;
                made = true;
            }
        }
        Ok(made)
    }

    /// Makes a new pair of keys, and advertises the others no more. Those
    /// still answer for what is bound to them, and sign what a client that
    /// trusts them asks for.
    ///
    /// # Errors
    ///
    /// If a file cannot be written or renamed. What a cut leaves is whole:
    /// the new keys are written before an old one is hidden.
    pub fn rotate(&mut self) -> io::Result<()> {
        let before = self.held.len();
        self.add(Use::Signing)?;
        self.add(Use::Exchange)?;
        for held in self.held[..before].iter_mut().filter(|held| held.is_advertised) {
            let name = held.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let hidden = self.folder.join(format!(".{name}"));
            fs::rename(&held.path, &hidden)?;
            held.path = hidden;
            held.is_advertised = false;
        }
        File::open(&self.folder)?.sync_all()
    }

    /// Removes the older key that goes by `name`: disks bound to it open no
    /// more without their passphrase. Whether there was one; an advertised
    /// key is not removed.
    ///
    /// # Errors
    ///
    /// If its file cannot be removed.
    pub fn forget(&mut self, name: &str) -> io::Result<bool> {
        let found =
            self.held.iter().position(|held| !held.is_advertised && held.key.is_named(name));
        let Some(at) = found else { return Ok(false) };
        fs::remove_file(&self.held[at].path)?;
        self.held.remove(at);
        File::open(&self.folder)?.sync_all()?;
        Ok(true)
    }

    /// Makes an advertised key for `purpose`.
    fn add(&mut self, purpose: Use) -> io::Result<()> {
        if self.held.len() >= KEYS_MAX {
            return Err(io::Error::other(format!(
                "the server has {KEYS_MAX} keys: forget old ones first"
            )));
        }
        let key = Jwk::new(purpose, new_key().map_err(io::Error::other)?);
        let text = key.write_whole().ok_or_else(|| io::Error::other("a key without a secret"))?;
        let path = self.folder.join(key.thumbprint() + ENDING);
        // Under another name until it is whole, which `open` leaves alone.
        let new = path.with_extension("new");
        let mut file =
            OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&new, &path)?;
        File::open(&self.folder)?.sync_all()?;
        let since = Some(SystemTime::now());
        self.held.push(Held { key, is_advertised: true, since, path });
        Ok(())
    }
}

/// The key in the file `path`.
fn read(path: &Path) -> Result<Held, String> {
    let text = zeroize::Zeroizing::new(fs::read(path).map_err(|err| err.to_string())?);
    let value: Value = serde_json::from_slice(&text).map_err(|_| "it is not JSON".to_owned())?;
    let key = Jwk::read(&value)
        .map_err(|err| err.to_string())?
        .filter(|key| key.secret.is_some())
        .ok_or("it holds no key of a key server")?;
    let since = fs::metadata(path).and_then(|data| data.modified()).ok();
    let is_advertised = !path.file_name().unwrap_or_default().to_string_lossy().starts_with('.');
    Ok(Held { key, is_advertised, since, path: path.to_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own, removed with it.
    pub(crate) struct Folder(pub PathBuf);

    impl Folder {
        pub(crate) fn new(name: &str) -> Folder {
            let path =
                std::env::temp_dir().join(format!("key-server-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_rotation_keeps_the_old_keys_for_what_is_bound_to_them() {
        let folder = Folder::new("rotation");
        let mut keys = Keys::open(&folder.0).unwrap();
        assert!(keys.make().unwrap() && !keys.make().unwrap());
        let old = keys.advertised(Use::Exchange).next().unwrap().thumbprint();
        keys.rotate().unwrap();

        let mut keys = Keys::open(&folder.0).unwrap();
        assert!(keys.refused.is_empty(), "{:?}", keys.refused);
        assert_eq!((keys.all().len(), keys.advertised(Use::Exchange).count()), (4, 1));
        assert_ne!(keys.advertised(Use::Exchange).next().unwrap().thumbprint(), old);
        assert!(keys.named(&old, Use::Exchange).is_some());
        assert!(keys.named(&old, Use::Signing).is_none());

        let new = keys.advertised(Use::Exchange).next().unwrap().thumbprint();
        assert!(!keys.forget(&new).unwrap(), "an advertised key stays");
        assert!(keys.forget(&old).unwrap());
        assert_eq!(Keys::open(&folder.0).unwrap().all().len(), 3);
    }

    #[test]
    fn a_file_without_a_whole_key_is_said_and_left() {
        let folder = Folder::new("refused");
        let mut keys = Keys::open(&folder.0).unwrap();
        keys.make().unwrap();
        let public = keys.advertised(Use::Signing).next().unwrap().write().to_string();
        fs::write(folder.0.join("public.jwk"), public).unwrap();
        fs::write(folder.0.join("torn.jwk"), "{\"kty\":").unwrap();
        fs::write(folder.0.join("unfinished.new"), "").unwrap();
        let keys = Keys::open(&folder.0).unwrap();
        assert_eq!((keys.all().len(), keys.refused.len()), (2, 2), "{:?}", keys.refused);
    }
}
