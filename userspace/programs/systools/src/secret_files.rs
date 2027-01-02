// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's own secrets on its disk: the secrets of services (ADR
//! 0217) and the keys of backups (ADR 0463), which are root's files, and
//! which the TPM can seal (ADR 0985), so that a disk that was taken out,
//! sold or thrown away does not hold them.
//!
//! Each stays where it is. While they are sealed, its file holds it
//! encrypted, and its plain copy is in memory, in [`LIVE`] under the same
//! path, where the service `secrets` opens it as the system starts
//! (`tpm secrets open`). So whoever keeps such a file writes and removes it
//! through [`SecretFiles`], and reads it where [`SecretFiles::plain`] says.
//! The key of all of them is in [`SEALED_KEY`], which only this computer's
//! TPM opens: on an encrypted disk they gain nothing by it.
//!
//! The TPM asks for no state of the start, as updates and changes to Secure
//! Boot would then lose the secrets. So whoever starts another system on
//! this very computer can open them; an encrypted disk keeps those out too.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use zeroize::Zeroizing;

/// The folder of the plain copies, in memory, and the key, sealed by the
/// TPM: there while the secrets are sealed. Spark reads both too.
pub use manifest::service::{LIVE_SECRETS as LIVE, SEALED_KEY};

/// The name of the key in [`LIVE`], which no path of a secret has, as each
/// has a folder.
const LIVE_KEY: &str = "key";

/// The first line of a sealed file. What follows is the nonce and the
/// sealed bytes.
const MARK: &[u8] = b"dukovo-sealed 1\n";

/// The bytes of the key.
const KEY: usize = 32;

/// The key of the sealed files.
pub type Key = Zeroizing<[u8; KEY]>;

/// The machine's secrets, or a test's.
pub struct SecretFiles {
    /// The tree the paths are in: `/`.
    root: PathBuf,
}

impl SecretFiles {
    /// This machine's.
    pub fn of_this_machine() -> SecretFiles {
        SecretFiles::in_tree(Path::new("/"))
    }

    /// Those of the system whose tree is at `root`.
    pub fn in_tree(root: &Path) -> SecretFiles {
        SecretFiles { root: root.to_owned() }
    }

    /// The place of `path`, from `/`, in the tree.
    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path.trim_start_matches('/'))
    }

    /// The plain copy of the secret `path` while they are sealed.
    fn live(&self, path: &str) -> PathBuf {
        self.at(LIVE).join(path.trim_start_matches('/'))
    }

    /// Whether the TPM seals the secrets.
    pub fn are_sealed(&self) -> bool {
        self.at(SEALED_KEY).exists()
    }

    /// Whether they are sealed and not open: the TPM did not give the key
    /// back, or the system has not got to it.
    pub fn are_locked(&self) -> bool {
        self.are_sealed() && !self.at(LIVE).join(LIVE_KEY).exists()
    }

    /// Where the secret `path` is to be read.
    pub fn plain(&self, path: &str) -> PathBuf {
        if self.are_sealed() { self.live(path) } else { self.at(path) }
    }

    /// Keeps `secret` as `path`, in place of what was there. The folder of
    /// `path` is there already.
    ///
    /// # Errors
    ///
    /// If a file cannot be written, or the secrets are sealed and not open.
    pub fn write(&self, path: &str, secret: &[u8]) -> io::Result<()> {
        if !self.are_sealed() {
            return replace(&self.at(path), secret);
        }
        let key = self.key()?;
        replace(&self.at(path), &sealed(&key, path, secret)?)?;
        self.write_live(path, secret)
    }

    /// Removes the secret `path`.
    ///
    /// # Errors
    ///
    /// If its file is not there or cannot be removed.
    pub fn remove(&self, path: &str) -> io::Result<()> {
        fs::remove_file(self.at(path))?;
        match fs::remove_file(self.live(path)) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        }
    }

    /// Seals the secrets `paths`: `seal` has the TPM seal a new key, and
    /// gives what to keep of it. Going on after a cut, `seal` is not asked
    /// again.
    ///
    /// # Errors
    ///
    /// If `seal` fails, or a file cannot be written. What was sealed by then
    /// is open all the same, and the next start seals the rest.
    pub fn turn_on(
        &self,
        paths: &[String],
        seal: impl FnOnce(&Key) -> io::Result<String>,
    ) -> io::Result<()> {
        if !self.are_sealed() {
            let mut key = Zeroizing::new([0; KEY]);
            fill(&mut key[..])?;
            let kept = seal(&key)?;
            // In memory first: with the sealed one on the disk, this is how
            // the secrets are read.
            self.open_with(paths, &key)?;
            make_folder(self.at(SEALED_KEY).parent().unwrap_or(&self.root))?;
            replace(&self.at(SEALED_KEY), kept.as_bytes())?;
        }
        self.seal_plain_ones(paths)
    }

    /// Has the secrets `paths` in plain on the disk again.
    ///
    /// # Errors
    ///
    /// If they are not open, or a file cannot be written. They stay sealed
    /// then; those that are plain already are open all the same.
    pub fn turn_off(&self, paths: &[String]) -> io::Result<()> {
        if !self.are_sealed() {
            return Ok(());
        }
        self.key()?;
        // All of them before the first is written: one that did not open
        // would be lost with the key.
        let secrets = paths
            .iter()
            .map(|path| match fs::read(self.live(path)) {
                Ok(secret) => Ok(Zeroizing::new(secret)),
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    Err(io::Error::other(format!("{path} is not open: set it again, or remove it")))
                }
                Err(err) => Err(err),
            })
            .collect::<io::Result<Vec<_>>>()?;
        for (path, secret) in paths.iter().zip(&secrets) {
            replace(&self.at(path), secret)?;
        }
        fs::remove_file(self.at(SEALED_KEY))?;
        sync_folder(&self.at(SEALED_KEY))?;
        fs::remove_dir_all(self.at(LIVE))
    }

    /// Stops sealing when the TPM no longer opens the key: removes the
    /// files of `paths` that are sealed, which nothing can read again.
    ///
    /// # Errors
    ///
    /// If a file cannot be removed.
    pub fn forget(&self, paths: &[String]) -> io::Result<()> {
        for path in paths {
            if fs::read(self.at(path))?.starts_with(MARK) {
                fs::remove_file(self.at(path))?;
            }
        }
        fs::remove_file(self.at(SEALED_KEY))?;
        sync_folder(&self.at(SEALED_KEY))?;
        match fs::remove_dir_all(self.at(LIVE)) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        }
    }

    /// Opens the secrets `paths` as the system starts: `unseal` has the TPM
    /// open what [`SecretFiles::turn_on`] kept. Gives those that do not
    /// open, each with why.
    ///
    /// # Errors
    ///
    /// If `unseal` fails, or nothing can be written in memory.
    pub fn open(
        &self,
        paths: &[String],
        unseal: impl FnOnce(&str) -> io::Result<Key>,
    ) -> io::Result<Vec<String>> {
        let key = unseal(&fs::read_to_string(self.at(SEALED_KEY))?)?;
        let damaged = self.open_with(paths, &key)?;
        // Those that a cut left in plain.
        self.seal_plain_ones(paths)?;
        Ok(damaged)
    }

    /// Writes the plain copies of `paths` and the key into memory.
    fn open_with(&self, paths: &[String], key: &Key) -> io::Result<Vec<String>> {
        let mut damaged = Vec::new();
        for path in paths {
            let bytes = Zeroizing::new(fs::read(self.at(path))?);
            match opened(key, path, &bytes) {
                Some(secret) => self.write_live(path, &secret)?,
                None => damaged.push(format!("{path} does not open with this computer's key")),
            }
        }
        // Last, as it says that the secrets are open.
        self.write_live(LIVE_KEY, &key[..])?;
        Ok(damaged)
    }

    /// Seals those of `paths` whose files are plain.
    fn seal_plain_ones(&self, paths: &[String]) -> io::Result<()> {
        let key = self.key()?;
        for path in paths {
            let bytes = Zeroizing::new(fs::read(self.at(path))?);
            if !bytes.starts_with(MARK) {
                self.write_live(path, &bytes)?;
                replace(&self.at(path), &sealed(&key, path, &bytes)?)?;
            }
        }
        Ok(())
    }

    /// The key, which is in memory while the secrets are open.
    fn key(&self) -> io::Result<Key> {
        let bytes = match fs::read(self.at(LIVE).join(LIVE_KEY)) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Err(io::Error::other(
                    "the secrets are sealed and this computer's TPM has not opened them: \
                     `tpm secrets status` says why",
                ));
            }
            Err(err) => return Err(err),
        };
        let mut key = Zeroizing::new([0; KEY]);
        if bytes.len() != KEY {
            return Err(io::Error::other(format!("{LIVE}/{LIVE_KEY} is damaged")));
        }
        key.copy_from_slice(&bytes);
        Ok(key)
    }

    /// Writes the plain copy of `path`, root's alone.
    fn write_live(&self, path: &str, secret: &[u8]) -> io::Result<()> {
        let place = self.live(path);
        make_folder(place.parent().unwrap_or(&self.root))?;
        replace(&place, secret)
    }
}

/// Makes `folder` and those above it that are missing, root's alone.
fn make_folder(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

/// Writes `bytes` in place of the file `path`, whole or not at all, with the
/// mode it had, or root's alone.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mode = fs::metadata(path).map_or(0o600, |data| data.mode() & 0o777);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = path.with_file_name(format!(".{name}.new"));
    let _ = fs::remove_file(&new);
    let mut file = OpenOptions::new().write(true).create_new(true).mode(mode).open(&new)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    if let Err(err) = written.and_then(|()| fs::rename(&new, path)) {
        let _ = fs::remove_file(&new);
        return Err(err);
    }
    sync_folder(path)
}

/// Has the disk hold what changed in the folder of `path`.
fn sync_folder(path: &Path) -> io::Result<()> {
    path.parent().map_or(Ok(()), |folder| File::open(folder)?.sync_all())
}

/// Fills `bytes` from the kernel.
fn fill(bytes: &mut [u8]) -> io::Result<()> {
    SystemRandom::new().fill(bytes).map_err(|_| io::Error::other("the kernel gave no random bytes"))
}

fn cipher(key: &Key) -> LessSafeKey {
    // A key of the length the algorithm takes is never refused.
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &key[..]).expect("a 32-byte key"))
}

/// The file of `secret`, sealed with `key` and bound to `path`, so that one
/// put in another's place does not open.
fn sealed(key: &Key, path: &str, secret: &[u8]) -> io::Result<Vec<u8>> {
    let mut nonce = [0; NONCE_LEN];
    fill(&mut nonce)?;
    let mut bytes = Zeroizing::new(secret.to_vec());
    // Not by growing it, which would leave a copy of the secret behind.
    let tag = cipher(key)
        .seal_in_place_separate_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(path.as_bytes()),
            &mut bytes,
        )
        .map_err(|_| io::Error::other("the secret is too long"))?;
    Ok([MARK, &nonce, &bytes, tag.as_ref()].concat())
}

/// The secret in `bytes`, the file of `path`: as it is if it is not sealed,
/// and `None` if `key` does not open it.
fn opened(key: &Key, path: &str, bytes: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let Some(rest) = bytes.strip_prefix(MARK) else {
        return Some(Zeroizing::new(bytes.to_vec()));
    };
    let (nonce, sealed) = rest.split_first_chunk::<NONCE_LEN>()?;
    let mut secret = Zeroizing::new(sealed.to_vec());
    let length = cipher(key)
        .open_in_place(
            Nonce::assume_unique_for_key(*nonce),
            Aad::from(path.as_bytes()),
            &mut secret,
        )
        .ok()?
        .len();
    secret.truncate(length);
    Some(secret)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEB: &str = "/system/state/spark/secrets/web/password";
    const NAS: &str = "/system/settings/backup/nas.key";

    /// A tree with two secrets, removed with it.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Tree {
            let path =
                std::env::temp_dir().join(format!("secret-files-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            let files = SecretFiles::in_tree(&path);
            for (path, secret) in [(WEB, "hunter2"), (NAS, "AGE-SECRET-KEY-1")] {
                make_folder(files.at(path).parent().unwrap()).unwrap();
                files.write(path, secret.as_bytes()).unwrap();
            }
            Tree(path)
        }

        fn files(&self) -> SecretFiles {
            SecretFiles::in_tree(&self.0)
        }

        /// As after a start: nothing is left of what was in memory.
        fn starts_again(&self) {
            let _ = fs::remove_dir_all(self.files().at(LIVE));
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn paths() -> Vec<String> {
        vec![WEB.into(), NAS.into()]
    }

    /// A TPM that hides nothing.
    fn seal(key: &Key) -> io::Result<String> {
        Ok(key.map(|byte| format!("{byte:02x}")).concat())
    }

    fn unseal(text: &str) -> io::Result<Key> {
        let mut key = Zeroizing::new([0; KEY]);
        for (at, byte) in key.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[2 * at..2 * at + 2], 16).unwrap();
        }
        Ok(key)
    }

    fn read(files: &SecretFiles, path: &str) -> String {
        fs::read_to_string(files.plain(path)).unwrap()
    }

    #[test]
    fn sealed_secrets_are_plain_in_memory_alone() {
        let tree = Tree::new("sealed");
        let files = tree.files();
        files.turn_on(&paths(), seal).unwrap();
        assert!(files.are_sealed() && !files.are_locked());
        for (path, secret) in [(WEB, "hunter2"), (NAS, "AGE-SECRET-KEY-1")] {
            let kept = fs::read(files.at(path)).unwrap();
            assert!(kept.starts_with(MARK));
            assert!(!kept.windows(secret.len()).any(|part| part == secret.as_bytes()));
            assert_eq!(read(&files, path), secret);
        }

        tree.starts_again();
        assert!(files.are_locked());
        let why = files.write(WEB, b"new").unwrap_err().to_string();
        assert!(why.contains("tpm secrets status"), "{why}");
        assert!(files.open(&paths(), unseal).unwrap().is_empty());
        assert_eq!(read(&files, WEB), "hunter2");

        files.write(WEB, b"new").unwrap();
        files.remove(NAS).unwrap();
        tree.starts_again();
        files.open(&[WEB.to_owned()], unseal).unwrap();
        assert_eq!(read(&files, WEB), "new");
        assert!(!files.plain(NAS).exists());

        files.turn_off(&[WEB.to_owned()]).unwrap();
        assert!(!files.are_sealed() && !files.at(LIVE).exists());
        assert_eq!(fs::read(files.at(WEB)).unwrap(), b"new");
    }

    #[test]
    fn a_cut_while_they_are_sealed_or_opened_loses_none() {
        let tree = Tree::new("cut");
        let files = tree.files();
        files.turn_on(&paths(), seal).unwrap();
        // One is plain on the disk, as either way leaves it halfway.
        fs::copy(files.live(NAS), files.at(NAS)).unwrap();
        tree.starts_again();
        files.open(&paths(), unseal).unwrap();
        assert!(fs::read(files.at(NAS)).unwrap().starts_with(MARK));
        assert_eq!(read(&files, NAS), "AGE-SECRET-KEY-1");

        // Sealing stopped before the key was on the disk: nothing is sealed.
        files.turn_off(&paths()).unwrap();
        let key = Zeroizing::new([1; KEY]);
        files.open_with(&paths(), &key).unwrap();
        assert!(!files.are_sealed());
        assert_eq!(read(&files, WEB), "hunter2");
        files.turn_on(&paths(), seal).unwrap();
        assert_eq!(read(&files, WEB), "hunter2");
    }

    #[test]
    fn what_a_cleared_tpm_lost_is_removed_and_the_rest_stays() {
        let tree = Tree::new("lost");
        let files = tree.files();
        files.turn_on(&paths(), seal).unwrap();
        fs::write(files.at(NAS), "set by hand").unwrap();
        tree.starts_again();
        files.forget(&paths()).unwrap();
        assert!(!files.are_sealed() && !files.at(WEB).exists());
        assert_eq!(read(&files, NAS), "set by hand");
    }

    #[test]
    fn a_file_in_another_s_place_or_damaged_does_not_open_and_is_said() {
        let tree = Tree::new("moved");
        let files = tree.files();
        files.turn_on(&paths(), seal).unwrap();
        fs::copy(files.at(WEB), files.at(NAS)).unwrap();
        tree.starts_again();
        let damaged = files.open(&paths(), unseal).unwrap();
        assert_eq!(damaged.len(), 1, "{damaged:?}");
        assert!(damaged[0].contains(NAS));
        assert_eq!(read(&files, WEB), "hunter2");
        assert!(!files.plain(NAS).exists(), "what is sealed is never handed out as the secret");
        // With one that does not open, none is made plain.
        let why = files.turn_off(&paths()).unwrap_err().to_string();
        assert!(why.contains(NAS) && files.are_sealed(), "{why}");
        assert!(fs::read(files.at(WEB)).unwrap().starts_with(MARK));

        fs::write(files.at(NAS), MARK).unwrap();
        tree.starts_again();
        assert_eq!(files.open(&paths(), unseal).unwrap().len(), 1);
    }
}
